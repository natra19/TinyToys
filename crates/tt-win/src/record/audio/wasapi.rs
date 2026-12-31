//! One WASAPI capture stream, shared and event driven: the loopback of an output, or an input.

use std::time::Duration;

use tt_core::capture::audio::{Format, Packet, RATE, SampleKind};
use windows::Win32::Foundation::{HANDLE, RPC_E_CHANGED_MODE};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::core::GUID;

use super::pump::{Endpoint, Gone};
use super::signal::event;
use crate::handle::OwnedHandle;

const TAG_PCM: u16 = 1;
const TAG_FLOAT: u16 = 3;
const TAG_EXTENSIBLE: u16 = 0xFFFE;
/// Size of the device's buffer, in 100 ns: 200 ms of slack for a busy PC.
const BUFFER: i64 = 2_000_000;
/// The extra bytes of `WAVEFORMATEXTENSIBLE` after `WAVEFORMATEX`.
const EXTENSION: u16 = 22;

pub(super) struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: OwnedHandle,
    format: Format,
}

/// 48 kHz stereo float, which Windows converts to from the device's own format.
fn wanted() -> WAVEFORMATEXTENSIBLE {
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: TAG_EXTENSIBLE,
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: EXTENSION,
        },
        Samples: WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: 3,
        SubFormat: GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71),
    }
}

/// The format a device's own description stands for.
///
/// # Safety
/// `format` points to a `WAVEFORMATEX` followed by `cbSize` bytes.
unsafe fn parse(format: *const WAVEFORMATEX) -> Option<Format> {
    // SAFETY: the structure is packed, so it is copied out.
    let base = unsafe { format.read_unaligned() };
    let (mut tag, mut mask) = (base.wFormatTag, 0);
    if tag == TAG_EXTENSIBLE && base.cbSize >= EXTENSION {
        // SAFETY: `cbSize` says the extension is there.
        let full = unsafe { format.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() };
        let sub = full.SubFormat;
        tag = u16::try_from(sub.data1).ok()?;
        mask = full.dwChannelMask;
    }
    let sample = match (tag, base.wBitsPerSample) {
        (TAG_PCM, 8) => SampleKind::U8,
        (TAG_PCM, 16) => SampleKind::I16,
        (TAG_PCM, 24) => SampleKind::I24,
        (TAG_PCM, 32) => SampleKind::I32,
        (TAG_FLOAT, 32) => SampleKind::F32,
        (TAG_FLOAT, 64) => SampleKind::F64,
        _ => return None,
    };
    Format::new(sample, base.nChannels, base.nSamplesPerSec, mask)
}

fn client(device: &IMMDevice) -> windows::core::Result<IAudioClient> {
    // SAFETY: a live device; COM is started on this thread.
    unsafe { device.Activate(CLSCTX_ALL, None) }
}

/// Initializes a client of `device`, with the wanted format or else the device's own.
fn initialize(device: &IMMDevice, flags: u32) -> windows::core::Result<(IAudioClient, Format)> {
    let first = client(device)?;
    let ours = wanted();
    let converting =
        flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    // SAFETY: a live client and a format that outlives the call.
    let done = unsafe {
        first.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            converting,
            BUFFER,
            0,
            (&raw const ours).cast(),
            None,
        )
    };
    let error = match done {
        // SAFETY: a whole `WAVEFORMATEXTENSIBLE`.
        Ok(()) => match unsafe { parse((&raw const ours).cast()) } {
            Some(format) => return Ok((first, format)),
            None => return Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()),
        },
        Err(error) => error,
    };
    if error.code() != AUDCLNT_E_UNSUPPORTED_FORMAT && error.code() != RPC_E_CHANGED_MODE {
        return Err(error);
    }
    // A client cannot be initialized twice.
    let second = client(device)?;
    // SAFETY: a live client.
    let mix = unsafe { second.GetMixFormat() }?;
    // SAFETY: on success a format allocated for the caller.
    let format = unsafe { parse(mix) };
    let done = match format {
        // SAFETY: the format the device just gave.
        Some(_) => unsafe {
            second.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, BUFFER, 0, mix, None)
        },
        None => Err(AUDCLNT_E_UNSUPPORTED_FORMAT.into()),
    };
    // SAFETY: allocated by `GetMixFormat` and not used afterwards.
    unsafe { CoTaskMemFree(Some(mix.cast_const().cast())) };
    done?;
    format
        .map(|format| (second, format))
        .ok_or_else(|| AUDCLNT_E_UNSUPPORTED_FORMAT.into())
}

impl Stream {
    /// Opens and starts `device`; `loopback` records what an output plays.
    pub(super) fn open(device: &IMMDevice, loopback: bool) -> windows::core::Result<Self> {
        let mut flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        if loopback {
            flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
        }
        let (client, format) = initialize(device, flags)?;
        let event = event()?;
        // SAFETY: an initialized client; the event lives as long as the stream.
        let capture = unsafe {
            client.SetEventHandle(event.0)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            capture
        };
        Ok(Self {
            client,
            capture,
            event,
            format,
        })
    }

    fn packets(&mut self, take: &mut dyn FnMut(Packet<'_>)) -> windows::core::Result<()> {
        // SAFETY: a live capture client, here and below.
        while unsafe { self.capture.GetNextPacketSize() }? > 0 {
            let (mut data, mut frames, mut flags, mut ticks) = (std::ptr::null_mut(), 0, 0, 0);
            // SAFETY: valid out pointers.
            unsafe {
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut ticks))
            }?;
            if frames == 0 {
                break;
            }
            let has = |flag: _AUDCLNT_BUFFERFLAGS| flags & flag.0 as u32 != 0;
            let length = frames as usize * self.format.frame_bytes();
            let silent = has(AUDCLNT_BUFFERFLAGS_SILENT) || data.is_null();
            take(Packet {
                // The performance counter in 100 ns units.
                time: (!has(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR))
                    .then(|| Duration::from_nanos(ticks.saturating_mul(100))),
                broken: has(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY),
                frames: frames as usize,
                // SAFETY: the buffer holds `frames` frames of the stream's format until
                // `ReleaseBuffer`, and the slice does not outlive this call.
                data: (!silent).then(|| unsafe { std::slice::from_raw_parts(data, length) }),
            });
            // SAFETY: releases what `GetBuffer` gave.
            unsafe { self.capture.ReleaseBuffer(frames) }?;
        }
        Ok(())
    }
}

impl Endpoint for Stream {
    fn format(&self) -> Format {
        self.format
    }

    fn event(&self) -> Option<HANDLE> {
        Some(self.event.0)
    }

    fn read(&mut self, take: &mut dyn FnMut(Packet<'_>)) -> Result<(), Gone> {
        self.packets(take).map_err(|error| {
            tracing::warn!(code = error.code().0, "a sound device stopped delivering");
            Gone
        })
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: a live client. It fails when the device is gone, and is closed anyway.
        let _ = unsafe { self.client.Stop() };
    }
}
