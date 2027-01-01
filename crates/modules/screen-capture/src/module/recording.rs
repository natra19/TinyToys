//! The engine's part of a screen recording: from the setup bar to the card. One at a time;
//! it lives beside the captures, which stay usable meanwhile.

use tt_core::capture::names::{FileKind, file_name};
use tt_core::capture::{Picture, Rect};

use super::engine::{Engine, Env};
use crate::flow::{Action, Input, Mode, Monitor};
use crate::record::card::Clip;
use crate::record::gif::Gif;
use crate::record::making::{Making, MakingMessage, MakingNext, Target};
use crate::record::session::{Command, Ending, Message, Next, Phase, Run, Saved};
use crate::record::tape::{Format, Order};
use crate::record::{Choices, text};
use crate::shot::Place;

/// Where the file of a recording goes and where its windows are.
fn target(run: &Run) -> Option<Target> {
    let order = run.order();
    let monitor = crate::scroll::home(order.region, run.monitors())?;
    Some(Target {
        folder: order.folder.clone(),
        name: order.name.clone(),
        place: Place {
            work: monitor.work,
            dpi: monitor.dpi,
        },
    })
}

/// A recording and what its card needs.
pub(crate) struct Recording {
    run: Run,
    /// The area as it looked when `Record` was pressed.
    picture: Option<Picture>,
}

impl<E: Env> Engine<E> {
    /// The record shortcut and the tray: stops what is recording, else opens the setup.
    pub(crate) fn record(&mut self) {
        if self.recording.is_some() {
            self.record_command(Command::Stop);
        } else if self.in_scrolling() {
            // its panel is the thing on screen: it ends first
        } else if self.session_mode() == Some(Mode::Record) {
            self.end();
        } else if self.session_mode().is_some() {
            self.input(Input::Do(Action::Record));
        } else {
            self.end();
            self.open_record();
        }
    }

    /// The frozen screen, ready to pick what is recorded.
    pub(super) fn open_record(&mut self) {
        self.start();
        self.input(Input::Do(Action::Record));
    }

    /// The setup cannot be offered: says why and takes the overlay away.
    pub(super) fn refuse_setup(&mut self) {
        let why = if self.recording.is_some() {
            text::ALREADY_RECORDING
        } else if self.making.is_some() {
            text::GIF_BUSY
        } else {
            return;
        };
        self.end();
        self.env.notice(why);
    }

    /// The overlay goes before anything is recorded.
    pub(super) fn begin_recording(&mut self, region: Rect, choices: Choices) {
        let Some((monitors, picture)) = self.picked(region) else {
            return;
        };
        self.end();
        let Some(folder) = self.env.recordings_folder(&self.record_settings.folder) else {
            self.env.notice(text::BAD_FOLDER);
            return;
        };
        let (format, extension) = if choices.gif() {
            let temp = self.env.capture_temp();
            (Format::Gif { temp }, "gif")
        } else {
            (Format::Mp4, "mp4")
        };
        let order = Order {
            format,
            region,
            folder,
            name: file_name(FileKind::Recording, self.env.now(), None, extension),
            frame_rate: self.record_settings.frame_rate,
            system: choices.system && !choices.gif(),
            microphone: choices.microphone && !choices.gif(),
            clicks: choices.clicks,
        };
        self.record_id += 1;
        let id = self.record_id;
        let run = Run::new(
            order,
            monitors,
            choices.countdown,
            self.record_settings.stop_key.clone(),
            self.env.studio(),
            self.env.record_view(id),
            self.env.record_post(id),
        );
        self.recording = Some(Recording { run, picture });
    }

    pub(crate) fn record_command(&mut self, command: Command) {
        self.record_message(self.record_id, Message::Command(command));
    }

    pub(crate) fn record_message(&mut self, id: u64, message: Message) {
        // a file that exists is told, whatever was recorded since
        if let Message::LateGif(saved, place) = message {
            self.show_card(*saved, place, None);
            return;
        }
        if id != self.record_id {
            return;
        }
        if let Message::Making(message) = message {
            self.making_message(message);
            return;
        }
        // In place: a panic leaves it for `stop`, which finishes the file.
        let Some(recording) = &mut self.recording else {
            return;
        };
        if let Next::Over(ending) = recording.run.handle(message) {
            self.conclude(*ending);
        }
    }

    pub(super) fn record_display_changed(&mut self) {
        if self.recording.is_none() {
            return;
        }
        let monitors = self.env.monitors();
        let Some(recording) = &mut self.recording else {
            return;
        };
        if let Next::Over(ending) = recording.run.display_changed(monitors) {
            self.conclude(*ending);
        }
    }

    pub(crate) fn record_phase(&self) -> Option<Phase> {
        self.recording.as_ref().map(|r| r.run.phase())
    }

    pub(crate) fn making_message(&mut self, message: MakingMessage) {
        let Some(making) = &mut self.making else {
            return;
        };
        match making.handle(message) {
            MakingNext::Stay => {}
            MakingNext::Made(saved) => {
                let place = making.place();
                // its window goes before the card shows
                self.making = None;
                let picture = self.made_picture.take();
                self.show_card(*saved, place, picture);
            }
            MakingNext::Gone(notice) => {
                self.making = None;
                self.made_picture = None;
                if let Some(notice) = notice {
                    self.env.notice(notice);
                }
            }
        }
    }

    /// Module off and quit: the recording is finished before this returns, and a GIF is
    /// waited for, a bounded time.
    pub(crate) fn finish_recording(&mut self) {
        let quit = self
            .recording
            .as_mut()
            .map(|r| (r.run.quit(), target(&r.run)));
        self.recording = None;
        let mut notices = Vec::new();
        if let Some(mut making) = self.making.take() {
            notices.push(making.quit());
        }
        if let Some((quit, target)) = quit {
            notices.extend(quit.notice);
            if let Some(gif) = quit.gif {
                let making = target.and_then(|target| self.start_making(gif, target));
                notices.push(making.map_or(text::GIF_NOT_SAVED, |mut making| making.quit()));
            }
        }
        self.record_id += 1;
        notices.extend(self.output().close_trim());
        for notice in notices {
            self.env.notice(notice);
        }
    }

    fn start_making(&mut self, gif: Gif, target: Target) -> Option<Making> {
        let id = self.record_id;
        Making::start(
            gif,
            target,
            self.env.scraps(),
            self.env.record_post(id),
            self.env.making_view(id),
        )
    }

    fn show_card(&mut self, saved: Saved, place: Place, picture: Option<Picture>) {
        self.output().recorded(Clip {
            saved,
            place,
            picture,
        });
    }

    /// `Esc` is the capture's while one is on screen, else the recording countdown's.
    pub(super) fn share_escape(&mut self) {
        let taken = self.busy();
        if let Some(recording) = &mut self.recording {
            recording.run.escape_free(taken);
        }
    }

    fn conclude(&mut self, ending: Ending) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        let region = recording.run.order().region;
        let target = target(&recording.run);
        let picture = recording.picture;
        // Its windows go before anything else shows.
        drop(recording.run);
        self.present();
        if let (Some(saved), Some(target)) = (ending.saved, &target) {
            self.show_card(saved, target.place, picture.clone());
        }
        if let (Some(gif), Some(target)) = (ending.gif, target) {
            self.making = self.start_making(gif, target);
            self.made_picture = picture;
            if let Some(making) = &mut self.making {
                making.present();
            }
        }
        if ending.microphone {
            self.setup_again(region, ending.notice);
        } else if let Some(notice) = ending.notice {
            self.env.notice(&notice);
        }
    }

    /// The microphone could not be opened: the setup bar returns with the reason, to be
    /// switched off.
    fn setup_again(&mut self, region: Rect, why: Option<String>) {
        if self.busy() {
            self.env
                .notice(tt_win::record::audio::MICROPHONE_UNAVAILABLE);
            return;
        }
        self.open_record();
        self.restore_setup(region, tt_win::record::audio::MICROPHONE_UNAVAILABLE);
        if self.session_mode().is_none()
            && let Some(why) = why
        {
            self.env.notice(&why);
        }
    }

    /// The monitors and the look of the selection, while the overlay is still up.
    fn picked(&self, region: Rect) -> Option<(Vec<Monitor>, Option<Picture>)> {
        let flow = self.flow()?;
        Some((flow.monitors(), flow.picture(region)))
    }
}
