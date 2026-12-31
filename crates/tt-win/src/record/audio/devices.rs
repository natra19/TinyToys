//! Choosing and opening the default devices, watching them, and listing microphones.

use std::sync::Arc;

use tt_core::capture::audio::Source;
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::{E_ACCESSDENIED, PROPERTYKEY};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::core::{HRESULT, PCWSTR, implement};

use super::signal::Signal;
use super::wasapi::Stream;
use super::{MicrophoneProblem, Opened, SoundError, Sources};
use crate::perf::devnode;

/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)`: there is no default device.
const NOT_FOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

/// COM on this thread for as long as the value lives.
pub(super) struct Com(bool);

impl Com {
    pub(super) fn start() -> Self {
        // SAFETY: balanced by `drop`. A thread already in the other mode can use COM as is.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: the matching call for the successful `CoInitializeEx`.
            unsafe { CoUninitialize() };
        }
    }
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: COM is started on this thread.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// The endpoint id.
fn id(device: &IMMDevice) -> windows::core::Result<Vec<u16>> {
    // SAFETY: a live device.
    let text = unsafe { device.GetId() }?;
    // SAFETY: on success a NUL-terminated string.
    let units = unsafe { text.as_wide() }.to_vec();
    // SAFETY: allocated by `GetId` for the caller and not used afterwards.
    unsafe { CoTaskMemFree(Some(text.0.cast_const().cast())) };
    Ok(units)
}

pub(super) fn problem(error: &windows::core::Error) -> MicrophoneProblem {
    match error.code() {
        E_ACCESSDENIED => MicrophoneProblem::Denied,
        NOT_FOUND => MicrophoneProblem::Missing,
        other => MicrophoneProblem::Failed(other.0),
    }
}

/// The default device of a source, opened and running, with its id.
fn open_default(
    enumerator: &IMMDeviceEnumerator,
    source: Source,
) -> windows::core::Result<(Stream, Vec<u16>)> {
    let flow = match source {
        Source::System => eRender,
        Source::Microphone => eCapture,
    };
    // SAFETY: a live enumerator.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }?;
    let stream = Stream::open(&device, source == Source::System)?;
    Ok((stream, id(&device)?))
}

/// The registration of [`Watch`], undone on drop.
struct Watching {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for Watching {
    fn drop(&mut self) {
        // SAFETY: registered in `open`; not called from a notification.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

pub(super) fn open(sources: Sources, signal: &Arc<Signal>) -> Result<Opened, SoundError> {
    let failed = |error: &windows::core::Error| {
        tracing::warn!(code = error.code().0, "a sound device could not be opened");
    };
    let enumerator = enumerator().inspect_err(failed);
    let mut opened = Opened {
        endpoints: Vec::new(),
        lost: Vec::new(),
        _keep: Box::new(()),
    };
    let mut ids = [None, None];
    // The microphone first: when it fails nothing else is opened.
    for (source, wanted) in [
        (Source::Microphone, sources.microphone),
        (Source::System, sources.system),
    ] {
        if !wanted {
            continue;
        }
        let device = enumerator.as_ref().map_err(Clone::clone);
        match device.and_then(|e| open_default(e, source).inspect_err(failed)) {
            Ok((stream, id)) => {
                ids[source as usize] = Some(id);
                opened.endpoints.push((source, Box::new(stream)));
            }
            Err(error) if source == Source::Microphone => {
                return Err(SoundError::Microphone(problem(&error)));
            }
            Err(_) => opened.lost.push(source),
        }
    }
    if let Ok(enumerator) = enumerator {
        let client: IMMNotificationClient = Watch {
            signal: Arc::clone(signal),
            ids,
        }
        .into();
        // SAFETY: a live enumerator and client.
        match unsafe { enumerator.RegisterEndpointNotificationCallback(&client) } {
            Ok(()) => opened._keep = Box::new(Watching { enumerator, client }),
            // A removed device still shows as an error of its stream.
            Err(error) => failed(&error),
        }
    }
    Ok(opened)
}

/// Tells the sound thread when a device it records goes away or stops being the default. The
/// calls come on a thread of Windows and must not block.
#[implement(IMMNotificationClient)]
pub(super) struct Watch {
    pub(super) signal: Arc<Signal>,
    /// The ids of the recorded devices, indexed by [`Source`].
    pub(super) ids: [Option<Vec<u16>>; 2],
}

impl Watch {
    fn recorded(&self, id: &PCWSTR) -> impl Iterator<Item = Source> {
        // SAFETY: Windows passes a terminated string or null.
        let id = (!id.is_null()).then(|| unsafe { id.as_wide() });
        [Source::System, Source::Microphone]
            .into_iter()
            .filter(move |&source| id.is_some() && self.ids[source as usize].as_deref() == id)
    }

    fn gone(&self, id: &PCWSTR) {
        for source in self.recorded(id) {
            self.signal.lose(source);
        }
    }
}

impl IMMNotificationClient_Impl for Watch_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        if state != DEVICE_STATE_ACTIVE {
            self.gone(id);
        }
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.gone(id);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        id: &PCWSTR,
    ) -> windows::core::Result<()> {
        let source = if flow == eRender {
            Source::System
        } else {
            Source::Microphone
        };
        let ours = self.recorded(id).any(|same| same == source);
        if role == eConsole && !ours && self.ids[source as usize].is_some() {
            self.signal.lose(source);
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

/// An input that could be recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Microphone {
    pub name: String,
    /// The one a recording uses.
    pub is_default: bool,
}

/// The active inputs; none is opened. Empty means the setup can say that there is none; whether
/// Windows lets the app use one shows only when it is opened.
pub fn microphones() -> Result<Vec<Microphone>, crate::OsError> {
    // Declared first, so that it is dropped after every COM object.
    let _com = Com::start();
    let enumerator = enumerator()?;
    // SAFETY: a live enumerator. There may be no default device.
    let default = unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .and_then(|device| id(&device))
        .ok();
    // SAFETY: a live enumerator.
    let devices = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) }?;
    let mut out = Vec::new();
    // SAFETY: a live collection, indexed below its count.
    for index in 0..unsafe { devices.GetCount() }? {
        // SAFETY: as above.
        let id = id(&unsafe { devices.Item(index) }?)?;
        let instance: Vec<u16> = r"SWD\MMDEVAPI\"
            .encode_utf16()
            .chain(id.iter().copied())
            .collect();
        let name = devnode::locate(&instance)
            .and_then(|node| devnode::string(node, &DEVPKEY_Device_FriendlyName))
            .unwrap_or_else(|| "Microphone".to_owned());
        out.push(Microphone {
            name,
            is_default: default.as_ref() == Some(&id),
        });
    }
    Ok(out)
}
