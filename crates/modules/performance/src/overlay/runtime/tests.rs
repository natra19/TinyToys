use std::cell::RefCell;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use tt_core::perf::Demand;
use tt_core::settings::{OverlayCorner, OverlayShow};

use super::*;
use crate::overlay::fake::{Log, Window, cpu, cpu_of, gpu, gpu_of, memory, sample, source};
use crate::overlay::{Foreground, NOTICE};

const WAIT: Duration = Duration::from_secs(10);

struct Rig {
    overlay: Controller,
    hub: Rc<Hub>,
    log: Rc<RefCell<Log>>,
    demands: Receiver<Demand>,
}

fn rig(settings: Overlay) -> Rig {
    let (make, demands) = source();
    let hub = Rc::new(Hub::new(make));
    let overlay = Controller::new(
        hub.clone(),
        settings,
        Rc::default(),
        Box::new(|| Box::new(|_| {})),
    );
    Rig {
        overlay,
        hub,
        log: Rc::default(),
        demands,
    }
}

impl Rig {
    fn on(&mut self) {
        let window = Box::new(Window(self.log.clone()));
        self.overlay.turn_on(window).unwrap();
    }

    fn last_line(&self) -> String {
        let log = self.log.borrow();
        let shown = log.shown.last().expect("something shown");
        shown.accessible.clone()
    }

    fn feed(&mut self) {
        let devices = vec![
            cpu(cpu_of(34.0)),
            memory(8 << 30),
            gpu(1, gpu_of(61.0, 67.0)),
        ];
        self.overlay.sample(sample(devices)).unwrap();
    }

    fn front(&mut self, covers_monitor: bool, exclusive: bool) -> Option<&'static str> {
        let front = Foreground {
            covers_monitor,
            exclusive,
            ..Foreground::default()
        };
        self.overlay.event(OverlayEvent::Foreground(front)).unwrap()
    }
}

#[test]
fn shown_it_samples_its_own_needs_and_places_itself() {
    let mut rig = rig(Overlay::default());
    rig.on();
    assert_eq!(
        rig.last_line(),
        "FPS n/a, CPU n/a, CPU temp n/a, GPU n/a, GPU temp n/a, RAM n/a"
    );
    let demand = rig.demands.recv_timeout(WAIT).unwrap();
    assert_eq!(demand, demand_for(&chosen(&Overlay::default()), false));
    rig.feed();
    assert_eq!(
        rig.last_line(),
        "FPS n/a, CPU 34%, CPU temp 58°C, GPU 61%, GPU temp 67°C, RAM 8 GB"
    );
    let log = rig.log.borrow();
    assert_eq!(log.placed, [Point { x: 12, y: 12 }]);
    assert_eq!(log.opacity, [85]);
}

#[test]
fn an_unchanged_value_is_not_drawn_again() {
    let mut rig = rig(Overlay::default());
    rig.on();
    rig.feed();
    rig.feed();
    assert_eq!(rig.log.borrow().shown.len(), 2);
}

#[test]
fn hidden_by_the_rule_there_is_no_demand_and_no_thread() {
    let mut rig = rig(Overlay {
        show: OverlayShow::Fullscreen,
        ..Overlay::default()
    });
    rig.on();
    assert!(!rig.hub.is_running() && rig.log.borrow().shown.is_empty());
    rig.front(true, false);
    assert!(rig.hub.is_running());
    rig.demands.recv_timeout(WAIT).unwrap();
    rig.front(false, false);
    assert!(!rig.hub.is_running());
    assert_eq!(rig.log.borrow().hidden, 1);
}

#[test]
fn switched_off_the_window_is_gone_and_late_samples_are_dropped() {
    let mut rig = rig(Overlay::default());
    rig.on();
    rig.overlay.turn_off();
    assert!(!rig.hub.is_running());
    rig.feed();
    let log = rig.log.borrow();
    assert_eq!((log.shown.len(), log.hidden, log.dropped), (1, 1, 1));
}

#[test]
fn settings_apply_at_once() {
    let mut rig = rig(Overlay::default());
    rig.on();
    rig.feed();
    let changed = Overlay {
        corner: OverlayCorner::BottomRight,
        opacity: 100,
        metrics: vec!["cpu".to_owned()],
        ..Overlay::default()
    };
    rig.overlay.settings_changed(&changed).unwrap();
    assert_eq!(rig.last_line(), "CPU 34%");
    let log = rig.log.borrow();
    assert_eq!(log.placed.last(), Some(&Point { x: 1708, y: 1038 }));
    assert_eq!(log.opacity, [85, 100]);
}

#[test]
fn what_is_unavailable_is_left_out_and_remembered() {
    let mut rig = rig(Overlay {
        metrics: vec!["cpu".to_owned(), "battery".to_owned()],
        ..Overlay::default()
    });
    rig.on();
    rig.feed();
    assert_eq!(rig.last_line(), "CPU 34%");
    assert!(rig.overlay.unavailable(Metric::Battery).is_some());
    rig.overlay.turn_off();
    rig.on();
    assert_eq!(rig.last_line(), "CPU n/a");
}

#[test]
fn exclusive_full_screen_hides_it_and_returns_the_notice() {
    let mut rig = rig(Overlay::default());
    rig.on();
    assert_eq!(rig.front(true, true), None);
    assert!(!rig.hub.is_running());
    assert_eq!(rig.front(false, false), Some(NOTICE));
    assert!(rig.hub.is_running());
}

#[test]
fn a_window_that_cannot_draw_is_an_error() {
    let mut rig = rig(Overlay::default());
    rig.log.borrow_mut().fails = true;
    let window = Box::new(Window(rig.log.clone()));
    assert!(rig.overlay.turn_on(window).is_err());
}

#[test]
fn a_new_size_or_screen_change_places_it_again_though_the_corner_is_the_same() {
    let mut rig = rig(Overlay::default());
    rig.on();
    rig.overlay.event(OverlayEvent::Sized((200, 30))).unwrap();
    rig.overlay.screens_changed().unwrap();
    assert_eq!(rig.log.borrow().placed, [Point { x: 12, y: 12 }; 3]);
}

#[test]
fn without_a_window_in_front_it_stays_on_its_monitor() {
    let mut rig = rig(Overlay::default());
    rig.log.borrow_mut().two_screens = true;
    rig.on();
    for monitor in [Some("two".to_owned()), None] {
        let front = Foreground {
            monitor,
            ..Foreground::default()
        };
        rig.overlay.event(OverlayEvent::Foreground(front)).unwrap();
    }
    assert_eq!(
        rig.log.borrow().placed.last(),
        Some(&Point { x: 1932, y: 12 })
    );
}
