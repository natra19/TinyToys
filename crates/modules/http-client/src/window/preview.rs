//! What the viewer can't show of a response as it is: the picture of an image, and an event
//! stream while it arrives.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Model, Rgba8Pixel, SharedPixelBuffer};

use super::Inner;
use super::state::{Picture, RES_BODY, Response, View};
use crate::response::Outcome;
use crate::response::show::picture_kind;
use crate::ui::HttpData;
use crate::viewer::{Content, Document, Language, Side};

/// The height of one row of the viewer.
const ROW: f32 = 20.0;
/// A stream is redrawn at most four times a second.
const REDRAW: Duration = Duration::from_millis(250);
/// The most megapixels and encoded bytes of a picture.
const MAX_PICTURE: u64 = 40_000_000;
const MAX_PICTURE_BYTES: u64 = 64 * 1024 * 1024;
/// The longer side the picture is decoded to.
const DECODED_SIDE: u32 = 2048;

struct Decoded {
    size: (u32, u32),
    pixels: Option<SharedPixelBuffer<Rgba8Pixel>>,
    note: &'static str,
}

fn decode(outcome: &Outcome) -> Decoded {
    let failed = |note| Decoded {
        size: (0, 0),
        pixels: None,
        note,
    };
    if outcome.body.len() > MAX_PICTURE_BYTES {
        return failed("Too large to preview. Save it to look at it.");
    }
    let Ok(bytes) = outcome.body.read(usize::MAX) else {
        return failed("Couldn't read the stored response. Send again.");
    };
    match tt_win::imaging::thumbnail(&bytes, DECODED_SIDE) {
        Ok(small) if u64::from(small.source.0) * u64::from(small.source.1) <= MAX_PICTURE => {
            let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(small.width, small.height);
            pixels.make_mut_bytes().copy_from_slice(&small.rgba);
            Decoded {
                size: small.source,
                pixels: Some(pixels),
                note: "",
            }
        }
        Ok(_) | Err(tt_win::imaging::ImageError::TooLarge) => {
            failed("Larger than 40 megapixels. Save it to look at it.")
        }
        Err(_) => failed("Couldn't show this picture. Save it to look at it."),
    }
}

impl Inner {
    /// Whether the shown response body is a picture to preview; starts decoding it once.
    pub(crate) fn render_picture(&self) -> bool {
        let (key, outcome) = {
            let state = self.state.borrow();
            let tab = state.current();
            let wanted = tab.res_tab == RES_BODY && tab.view == View::Preview;
            match tab.outcome().filter(|_| wanted) {
                Some(outcome) => ((tab.key, tab.serial), outcome.clone()),
                None => return false,
            }
        };
        let Some(kind) = picture_kind(&outcome) else {
            return false;
        };
        if self
            .state
            .borrow()
            .picture
            .as_ref()
            .is_some_and(|p| p.0 == key)
        {
            return true;
        }
        self.state.borrow_mut().picture = Some((key, Picture::default()));
        let job = self.job(
            move || decode(&outcome),
            move |window, decoded| {
                if let Some((wanted, picture)) = &mut window.state.borrow_mut().picture
                    && *wanted == key
                {
                    *picture = Picture {
                        image: decoded.pixels.map(Image::from_rgba8).unwrap_or_default(),
                        size: decoded.size,
                        kind: kind.to_owned(),
                        note: decoded.note.to_owned(),
                    };
                }
                window.sync();
            },
        );
        self.services.desktop.run(job);
        true
    }

    pub(crate) fn sync_picture(&self, data: &HttpData<'_>) {
        let state = self.state.borrow();
        let tab = state.current();
        let offered = tab.outcome().is_some_and(|o| picture_kind(o).is_some());
        data.set_preview_available(offered);
        let shown = state
            .picture
            .as_ref()
            .filter(|(key, _)| *key == (tab.key, tab.serial))
            .map(|(_, picture)| picture);
        data.set_picture(shown.map(|p| p.image.clone()).unwrap_or_default());
        data.set_picture_width(shown.map_or(0, |p| p.size.0 as i32));
        data.set_picture_height(shown.map_or(0, |p| p.size.1 as i32));
        data.set_picture_kind(shown.map_or("", |p| p.kind.as_str()).into());
        data.set_picture_note(shown.map_or("", |p| p.note.as_str()).into());
    }

    /// Whether the end of what the viewer holds is in sight.
    fn at_tail(&self) -> bool {
        let view = self.viewer.view();
        let end = view.rows.row_count() as f32 * ROW - self.viewer_height.get();
        view.scroll >= end - ROW
    }

    /// Whether the current tab is receiving an event stream; redraws its view when it is
    /// time. The view follows the newest only while the user is there: after scrolling back
    /// it stays as it is.
    pub(crate) fn render_stream(&self) -> bool {
        let shown = {
            let state = self.state.borrow();
            let tab = state.current();
            let Response::Waiting(waiting) = &tab.response else {
                return false;
            };
            let live = waiting.watch.live();
            if !live.streaming {
                return false;
            }
            let shown = state.stream_shown.filter(|shown| shown.0 == tab.key);
            (tab.key, live.version, waiting.watch.clone(), shown)
        };
        let (key, version, watch, shown) = shown;
        let behind = shown.is_some() && !self.at_tail();
        self.ui.global::<HttpData<'_>>().set_stream_behind(behind);
        let due = shown.is_none_or(|(_, drawn, when)| drawn != version && when.elapsed() >= REDRAW);
        if behind || !due {
            return true;
        }
        if shown.is_none() {
            // the viewer may hold another tab's response
            self.viewer.set_content(None);
        }
        let version = {
            let mut state = self.state.borrow_mut();
            // the viewer has no size yet the first time, so that one is drawn once more
            let version = if shown.is_none() { u64::MAX } else { version };
            state.stream_shown = Some((key, version, Instant::now()));
            state.rendered = None;
            version
        };
        let job = self.job(
            move || {
                let text: Arc<str> = watch.text().into();
                Document::new(text, Language::Plain, &AtomicBool::new(false))
            },
            move |window, document| {
                let current = window.state.borrow().stream_shown.map(|s| (s.0, s.1));
                if current != Some((key, version)) {
                    return;
                }
                let Some(document) = document.filter(|d| !d.text().is_empty()) else {
                    return;
                };
                let last = document.line_count().saturating_sub(1);
                window.viewer.set_content(Some(Content::plain(document)));
                window.viewer.reveal(Side::Left, last as u32, 0);
            },
        );
        self.services.desktop.run(job);
        true
    }

    /// `Newest`: back to the end of a stream that was scrolled back.
    pub(crate) fn follow_stream(&self) -> bool {
        self.state.borrow_mut().stream_shown = None;
        true
    }
}
