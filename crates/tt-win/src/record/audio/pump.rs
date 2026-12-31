//! From the devices into the mixed stream and on to the recorder. Time is given from outside.

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::time::Duration;

use tt_core::capture::audio::{Format, Packet, SoundStream, Source};
use windows::Win32::Foundation::HANDLE;

use super::Sources;

/// A packet is mixed this long after it was captured, so that late ones still find their place
/// and a pause is known before the sound of its time is handed out.
const LATENCY: Duration = Duration::from_millis(200);
/// Sound from before the devices opened, silent, so that a first picture composed a moment
/// earlier has sound from its start too.
const LEAD: Duration = Duration::from_secs(1);
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SourceState {
    /// Not asked for.
    #[default]
    Off,
    Live,
    /// Removed, changed or never there: silence.
    Lost,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SoundStatus {
    pub system: SourceState,
    pub microphone: SourceState,
}

/// The status, readable from any thread.
#[derive(Default)]
pub(super) struct Board([AtomicU8; 2]);

impl Board {
    fn set(&self, source: Source, state: SourceState) {
        self.0[source as usize].store(state as u8, SeqCst);
    }

    fn get(&self, source: Source) -> SourceState {
        match self.0[source as usize].load(SeqCst) {
            1 => SourceState::Live,
            2 => SourceState::Lost,
            _ => SourceState::Off,
        }
    }

    pub(super) fn read(&self) -> SoundStatus {
        SoundStatus {
            system: self.get(Source::System),
            microphone: self.get(Source::Microphone),
        }
    }
}

/// The device is gone or its stream no longer works.
#[derive(Debug)]
pub(super) struct Gone;

/// An open, running capture device; dropping it closes it.
pub(super) trait Endpoint {
    fn format(&self) -> Format;
    /// Signalled when there is something to read.
    fn event(&self) -> Option<HANDLE>;
    /// Every packet waiting now.
    fn read(&mut self, take: &mut dyn FnMut(Packet<'_>)) -> Result<(), Gone>;
}

pub(super) type Output = Box<dyn FnMut(Duration, &[i16]) + Send>;

pub(super) struct Pump<'a> {
    stream: SoundStream,
    endpoints: [Option<Box<dyn Endpoint>>; 2],
    output: Option<Output>,
    board: &'a Board,
    told: SoundStatus,
}

impl<'a> Pump<'a> {
    pub(super) fn new(now: Duration, sources: Sources, board: &'a Board) -> Self {
        for (source, wanted) in [
            (Source::System, sources.system),
            (Source::Microphone, sources.microphone),
        ] {
            if wanted {
                board.set(source, SourceState::Live);
            }
        }
        Self {
            stream: SoundStream::new(now.saturating_sub(LEAD)),
            endpoints: [None, None],
            output: None,
            board,
            told: board.read(),
        }
    }

    pub(super) fn add(&mut self, source: Source, endpoint: Box<dyn Endpoint>) {
        self.stream.connect(source, endpoint.format());
        self.endpoints[source as usize] = Some(endpoint);
    }

    /// Closes the source's device at once.
    pub(super) fn lose(&mut self, source: Source) {
        if self.board.get(source) == SourceState::Live {
            self.endpoints[source as usize] = None;
            self.board.set(source, SourceState::Lost);
        }
    }

    /// The status, once after each change.
    pub(super) fn changed(&mut self) -> Option<SoundStatus> {
        let now = self.board.read();
        (now != std::mem::replace(&mut self.told, now)).then_some(now)
    }

    pub(super) fn events(&self) -> Vec<HANDLE> {
        let endpoints = self.endpoints.iter().flatten();
        endpoints.filter_map(|e| e.event()).collect()
    }

    /// From here on the stream is handed out, from its start.
    pub(super) fn begin(&mut self, output: Output) {
        self.output = Some(output);
    }

    fn read(&mut self, now: Duration) {
        for source in [Source::System, Source::Microphone] {
            let Some(endpoint) = &mut self.endpoints[source as usize] else {
                continue;
            };
            let stream = &mut self.stream;
            let read = endpoint.read(&mut |packet| stream.packet(source, packet, now));
            if read.is_err() {
                self.lose(source);
            }
        }
    }

    /// Until the recorder is connected everything is kept.
    fn hand_out(&mut self, until: Duration) {
        if let Some(output) = &mut self.output {
            self.stream
                .drain(until, |time, samples| output(time, samples));
        }
    }

    /// Reads what the devices have and hands out what is old enough.
    pub(super) fn turn(&mut self, now: Duration) {
        self.read(now);
        self.hand_out(now.saturating_sub(LATENCY));
    }

    /// The end, at `at`: closes the devices and hands out everything up to then.
    pub(super) fn finish(&mut self, at: Duration) {
        self.read(at);
        self.endpoints = [None, None];
        self.hand_out(at);
    }
}
