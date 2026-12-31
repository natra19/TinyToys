use std::cell::Cell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use super::*;
use crate::capture::picture::BYTES_PER_PIXEL;

const WIDTH: u32 = 200;
const HEIGHT: u32 = 300;
/// Pixels one notch scrolls unless a test says otherwise.
const PER_NOTCH: f64 = 80.0;

/// A page with distinct rows behind a view, with the faults the tests ask for.
struct Page {
    height: u32,
    rows: u32,
    header: u32,
    offset: u32,
    per_notch: f64,
    now: Duration,
    changed: bool,
    commands: VecDeque<(usize, Command)>,
    wheels: Vec<i32>,
    /// Shows a flat block at this page row until this many frames were taken.
    late: Option<(u32, u32)>,
    frames: u32,
    /// From this wheel step on, every view is unrelated noise.
    garbage_after: Option<usize>,
    closed_after: Option<usize>,
    /// The wheel step with this number moves this many times as far.
    jump: Option<(usize, f64)>,
    gates: VecDeque<Gate>,
    /// Pixels the person scrolls, each once this many wheel steps were sent.
    hand: VecDeque<(usize, i32)>,
    /// The target drops what is less than a whole notch.
    whole_notches: bool,
    /// This wheel call finds a key just pressed.
    paused_call: Option<usize>,
    calls: usize,
    step_takes: Duration,
    position: bool,
}

impl Page {
    fn new(rows: u32) -> Self {
        Self {
            height: HEIGHT,
            rows,
            header: 0,
            offset: 0,
            per_notch: PER_NOTCH,
            now: Duration::ZERO,
            changed: true,
            commands: VecDeque::from([(0, Command::Scroll)]),
            wheels: Vec::new(),
            late: None,
            frames: 0,
            garbage_after: None,
            closed_after: None,
            jump: None,
            gates: VecDeque::new(),
            hand: VecDeque::new(),
            whole_notches: false,
            paused_call: None,
            calls: 0,
            step_takes: Duration::ZERO,
            position: false,
        }
    }

    fn pixel(seed: u32, x: u32, y: u32) -> [u8; 4] {
        let mut h = (x / 4).wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B) ^ seed;
        h ^= h >> 13;
        h = h.wrapping_mul(0xC2B2_AE35);
        h ^= h >> 16;
        let [b, g, r, _] = h.to_le_bytes();
        [b, g, r, 255]
    }

    fn view(&self) -> Picture {
        let garbage = self.garbage_after.is_some_and(|n| self.wheels.len() >= n);
        let mut bytes = Vec::with_capacity((WIDTH * self.height) as usize * BYTES_PER_PIXEL);
        for y in 0..self.height {
            for x in 0..WIDTH {
                let row = self.offset + y - self.header.min(y);
                let pixel = if garbage {
                    Self::pixel(self.frames, x, y)
                } else if y < self.header {
                    Self::pixel(7, x, y)
                } else if self.late.is_some_and(|(top, until)| {
                    self.frames < until && (top..top + 40).contains(&row)
                }) {
                    [200, 200, 200, 255]
                } else {
                    Self::pixel(1, x, row)
                };
                bytes.extend_from_slice(&pixel);
            }
        }
        Picture::new(WIDTH, self.height, bytes).unwrap()
    }

    fn end(&self) -> u32 {
        self.rows + self.header - self.height
    }
}

impl Desk for Page {
    fn now(&self) -> Duration {
        self.now
    }

    fn frame(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
        if self.closed_after.is_some_and(|n| self.wheels.len() >= n) {
            return Err(End::TargetClosed);
        }
        let loads = self.late.is_some_and(|(_, until)| until == self.frames + 1);
        if !self.changed && !loads {
            self.now += wait;
            // Time passes for a late load even without movement.
            if self.late.is_some() {
                self.frames += 1;
            }
            return Ok(None);
        }
        self.changed = false;
        self.frames += 1;
        self.now += Duration::from_millis(16);
        Ok(Some(self.view()))
    }

    fn extent(&mut self) -> Option<Extent> {
        self.position.then(|| Extent {
            position: f64::from(self.offset),
            view: f64::from(self.height),
            total: f64::from(self.rows + self.header),
            viewport_px: self.height,
        })
    }

    fn command(&mut self) -> Option<Command> {
        // The person takes over only once scrolling has been told to stop.
        let stopping = self.commands.front().is_some_and(|&(after, command)| {
            command == Command::StopScrolling && after <= self.wheels.len()
        });
        if let Some(&(after, by)) = self.hand.front()
            && after <= self.wheels.len()
            && !stopping
        {
            self.hand.pop_front();
            self.offset = self.offset.saturating_add_signed(by).min(self.end());
            self.changed = true;
            return None;
        }
        let due = self.commands.front()?.0 <= self.wheels.len();
        due.then(|| self.commands.pop_front().map(|c| c.1))
            .flatten()
    }

    fn gate(&mut self) -> Gate {
        self.gates.pop_front().unwrap_or(Gate::Clear)
    }

    fn wheel(&mut self, delta: i32) -> Result<Sent, ScrollStop> {
        self.calls += 1;
        if self.paused_call == Some(self.calls) {
            return Ok(Sent::Paused);
        }
        self.wheels.push(delta);
        self.now += self.step_takes;
        let factor = match self.jump {
            Some((n, factor)) if n == self.wheels.len() => factor,
            _ => 1.0,
        };
        let mut notches = f64::from(delta) / 120.0;
        if self.whole_notches {
            notches = notches.trunc();
        }
        let by = notches * self.per_notch * factor;
        let to = (f64::from(self.offset) + by).clamp(0.0, f64::from(self.end()));
        let to = to.round() as u32;
        self.changed |= to != self.offset;
        self.offset = to;
        Ok(Sent::Yes)
    }
}

/// Runs the capture. When scrolling stops, the person presses Done.
fn capture(page: &mut Page) -> (Outcome, Vec<Event>) {
    // A test that would run on for ever ends here.
    page.commands.push_back((5000, Command::Done));
    let mut events = Vec::new();
    struct Stopped<'a>(&'a mut Page, Rc<Cell<bool>>);
    impl Desk for Stopped<'_> {
        fn now(&self) -> Duration {
            self.0.now()
        }
        fn frame(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
            self.0.frame(wait)
        }
        fn extent(&mut self) -> Option<Extent> {
            self.0.extent()
        }
        fn command(&mut self) -> Option<Command> {
            if self.1.get() {
                return Some(Command::Done);
            }
            self.0.command()
        }
        fn gate(&mut self) -> Gate {
            self.0.gate()
        }
        fn wheel(&mut self, delta: i32) -> Result<Sent, ScrollStop> {
            self.0.wheel(delta)
        }
    }
    let stop = Rc::new(Cell::new(false));
    let seen = stop.clone();
    let mut desk = Stopped(page, stop);
    let outcome = run(&mut desk, 8, &mut |event| {
        if matches!(event, Event::ScrollingStopped(_)) {
            seen.set(true);
        }
        events.push(event);
    })
    .unwrap();
    (outcome, events)
}

/// The picture holds the page's rows in order, without gap or repeat.
fn assert_page(outcome: &Outcome, page: &Page) {
    let picture = &outcome.stitched.as_ref().unwrap().as_ref().unwrap().picture;
    for y in page.header..picture.height() {
        let at = (y * WIDTH) as usize * BYTES_PER_PIXEL;
        let want = Page::pixel(1, 40, y - page.header);
        assert_eq!(&picture.bgra()[at + 160..at + 164], &want, "row {y}");
    }
}

fn height(outcome: &Outcome) -> u32 {
    outcome
        .stitched
        .as_ref()
        .unwrap()
        .as_ref()
        .unwrap()
        .picture
        .height()
}

fn pauses(events: &[Event]) -> Vec<bool> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Paused(paused) => Some(*paused),
            _ => None,
        })
        .collect()
}

fn stops(events: &[Event]) -> Vec<ScrollStop> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::ScrollingStopped(reason) => Some(*reason),
            _ => None,
        })
        .collect()
}

#[test]
fn scrolls_a_page_to_its_end() {
    let mut page = Page::new(1500);
    let (outcome, events) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_eq!(height(&outcome), 1500);
    assert_page(&outcome, &page);
    assert_eq!(page.wheels[0], 60);
    assert!(events.contains(&Event::ScrollingStarted));
    assert!(page.wheels.iter().all(|&d| d > 0), "{:?}", page.wheels);
}

#[test]
fn keeps_a_sticky_header_once() {
    let mut page = Page::new(1200);
    page.header = 40;
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_eq!(height(&outcome), 1240);
    assert_page(&outcome, &page);
}

#[test]
fn ends_sooner_when_the_position_says_end() {
    let without = {
        let mut page = Page::new(900);
        capture(&mut page);
        page.wheels.len()
    };
    let mut page = Page::new(900);
    page.position = true;
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_eq!(height(&outcome), 900);
    assert!(page.wheels.len() < without);
}

#[test]
fn takes_in_content_that_loads_late() {
    let mut page = Page::new(1200);
    page.late = Some((500, 20));
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_page(&outcome, &page);
}

#[test]
fn says_when_the_target_does_not_scroll() {
    let mut page = Page::new(1200);
    page.per_notch = 0.0;
    let (outcome, events) = capture(&mut page);
    assert_eq!(stops(&events), [ScrollStop::NoMovement]);
    assert_eq!(outcome.end, End::Done);
    assert_eq!(page.wheels, [60, 120, 120]);
    assert_eq!(height(&outcome), HEIGHT);
}

#[test]
fn stops_after_ten_seconds_without_a_match() {
    let mut page = Page::new(5000);
    page.garbage_after = Some(5);
    let (outcome, events) = capture(&mut page);
    assert_eq!(outcome.end, End::LostMatch);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, Event::Progress { lost: Some(_), .. }))
    );
    assert!(page.now < Duration::from_secs(30));
    assert!(page.wheels.iter().any(|&d| d < 0), "tried to go back");
    assert!(outcome.stitched.unwrap().unwrap().warnings.lost);
}

#[test]
fn recovers_when_a_step_goes_much_too_far() {
    let mut page = Page::new(1500);
    page.jump = Some((4, 3.0));
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_eq!(height(&outcome), 1500);
    assert_page(&outcome, &page);
}

#[test]
fn keeps_the_picture_when_the_target_closes() {
    let mut page = Page::new(3000);
    page.closed_after = Some(6);
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::TargetClosed);
    assert!(height(&outcome) > HEIGHT);
    assert_eq!(page.wheels.len(), 6);
}

#[test]
fn ends_at_the_time_limit() {
    let mut page = Page::new(100_000);
    page.step_takes = SCROLL_LIMIT / 4;
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::TimeLimit);
    assert_eq!(page.wheels.len(), 4);
}

#[test]
fn ends_when_the_picture_is_full() {
    let mut page = Page::new(40_000);
    page.height = 2000;
    page.per_notch = 500.0;
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::Full);
    assert_eq!(height(&outcome), crate::capture::stitch::MAX_ROWS);
}

#[test]
fn done_in_the_middle_sends_nothing_more() {
    let mut page = Page::new(5000);
    page.commands.push_back((4, Command::Done));
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::Done);
    assert_eq!(page.wheels.len(), 4);
    assert!(height(&outcome) > HEIGHT);
}

#[test]
fn stop_scrolling_keeps_the_capture_running() {
    let mut page = Page::new(5000);
    page.commands.push_back((4, Command::StopScrolling));
    let (outcome, events) = capture(&mut page);
    assert_eq!(stops(&events), [ScrollStop::Requested]);
    assert_eq!((outcome.end, page.wheels.len()), (End::Done, 4));
}

#[test]
fn cancel_drops_the_picture() {
    let mut page = Page::new(5000);
    page.commands.push_back((3, Command::Cancel));
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::Cancelled);
    assert!(outcome.stitched.is_none());
}

#[test]
fn a_held_key_pauses_and_a_moved_pointer_stops() {
    let mut page = Page::new(5000);
    page.gates = VecDeque::from([
        Gate::Clear,
        Gate::Clear,
        Gate::Paused,
        Gate::Paused,
        Gate::Clear,
        Gate::Stop(ScrollStop::PointerMoved),
    ]);
    let (outcome, events) = capture(&mut page);
    assert_eq!(page.wheels.len(), 2);
    assert_eq!(stops(&events), [ScrollStop::PointerMoved]);
    assert_eq!(outcome.end, End::Done);
    assert_eq!(pauses(&events), [true, false]);
}

#[test]
fn an_elevated_target_is_never_sent_to() {
    let mut page = Page::new(5000);
    page.gates = VecDeque::from([Gate::Stop(ScrollStop::Elevated)]);
    let (_, events) = capture(&mut page);
    assert!(page.wheels.is_empty());
    assert_eq!(stops(&events), [ScrollStop::Elevated]);
}

/// The person scrolls: the page moves before each wait.
#[test]
fn joins_what_the_person_scrolls() {
    struct Hand(Page, u32);
    impl Desk for Hand {
        fn now(&self) -> Duration {
            self.0.now
        }
        fn frame(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
            self.1 += 1;
            if (2..12).contains(&self.1) {
                self.0.offset += 50;
                self.0.changed = true;
            }
            self.0.frame(wait)
        }
        fn extent(&mut self) -> Option<Extent> {
            None
        }
        fn command(&mut self) -> Option<Command> {
            (self.1 > 15).then_some(Command::Done)
        }
        fn gate(&mut self) -> Gate {
            Gate::Clear
        }
        fn wheel(&mut self, _: i32) -> Result<Sent, ScrollStop> {
            panic!("nothing is sent while the person scrolls")
        }
    }
    let mut page = Page::new(2000);
    page.commands.clear();
    let mut hand = Hand(page, 0);
    let outcome = run(&mut hand, 8, &mut |_| {}).unwrap();
    assert_eq!(outcome.end, End::Done);
    assert_eq!(height(&outcome), HEIGHT + 500);
    assert_page(&outcome, &hand.0);
}

#[test]
fn a_key_pressed_just_before_the_step_only_pauses_it() {
    let mut page = Page::new(1500);
    page.paused_call = Some(3);
    let (outcome, events) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert!(stops(&events).is_empty());
    assert_eq!(pauses(&events), [true, false]);
    assert_eq!(page.calls, page.wheels.len() + 1);
    assert_page(&outcome, &page);
}

#[test]
fn scrolling_back_by_hand_after_automatic_is_not_refused() {
    let mut page = Page::new(3000);
    page.commands.push_back((6, Command::StopScrolling));
    page.hand = VecDeque::from([(6, -60), (6, -60), (6, -60)]);
    // Done comes once the hand is through, not from the stop.
    page.commands.push_back((6, Command::Done));
    let mut events = Vec::new();
    let outcome = run(&mut page, 8, &mut |e| events.push(e)).unwrap();
    assert_eq!(outcome.end, End::Done);
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, Event::Progress { lost: Some(_), .. })),
        "{events:?}"
    );
    assert_page(&outcome, &page);
}

#[test]
fn scrolls_on_to_the_end_after_the_person_went_back() {
    let mut page = Page::new(1500);
    page.hand = (0..8)
        .map(|_| (0, 60))
        .chain((0..6).map(|_| (0, -60)))
        .collect();
    let (outcome, events) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached, "{events:?}");
    assert_eq!(height(&outcome), 1500);
    assert_page(&outcome, &page);
}

#[test]
fn learns_that_a_target_drops_less_than_a_notch() {
    let mut page = Page::new(1500);
    page.per_notch = 60.0;
    page.whole_notches = true;
    let (outcome, _) = capture(&mut page);
    assert_eq!(outcome.end, End::EndReached);
    assert_eq!(height(&outcome), 1500);
    // The first step is half a notch; after it nothing smaller than a notch is wasted.
    let small = page.wheels.iter().filter(|&&d| d < 120).count();
    assert_eq!(small, 1, "{:?}", page.wheels);
}

#[test]
fn refuses_a_region_too_low() {
    let mut page = Page::new(1000);
    page.height = 150;
    assert!(run(&mut page, 8, &mut |_| {}).is_err());
}

#[test]
fn a_locked_session_ends_with_the_part_so_far() {
    let mut page = Page::new(5000);
    page.commands.push_back((4, Command::Lock));
    let (outcome, _) = capture(&mut page);
    assert_eq!((outcome.end, page.wheels.len()), (End::Locked, 4));
    assert!(height(&outcome) > HEIGHT);
}

#[test]
fn a_picture_too_large_to_allocate_ends_without_aborting() {
    let mut page = Page::new(5000);
    page.commands.push_back((3, Command::Done));
    crate::capture::stitch::FAIL_PICTURE.set(true);
    let (outcome, _) = capture(&mut page);
    crate::capture::stitch::FAIL_PICTURE.set(false);
    assert_eq!(outcome.end, End::Done);
    assert!(matches!(outcome.stitched, Some(Err(_))));
}
