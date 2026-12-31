//! Pictures of Connections, File users, freeze, find window, `Not responding` and core labels.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::perf::*;
use tt_core::settings::PerformanceTab;
use tt_win::restart_manager::FileUsersError;
use tt_win::window_at::Picked;

use super::{Screen, fill, many};
use crate::engine::Event;
use crate::file_users::Holder;
use crate::ui::{FindState, ProcData};
use crate::window::fake::*;

fn endpoint(protocol: Protocol, port: u16, state: Option<TcpState>, pid: u32) -> Endpoint {
    let v6 = port.is_multiple_of(3);
    let here: IpAddr = if v6 {
        Ipv6Addr::LOCALHOST.into()
    } else {
        Ipv4Addr::LOCALHOST.into()
    };
    let there: IpAddr = if v6 {
        Ipv6Addr::new(0x2001, 0xdb8, 0x85a3, 0, 0, 0x8a2e, 0x370, 0x7334).into()
    } else {
        Ipv4Addr::new(192, 0, 2, 80).into()
    };
    let connected = state.is_some_and(|s| s != TcpState::Listening);
    Endpoint {
        protocol,
        local: SocketAddr::new(here, port),
        remote: connected.then(|| SocketAddr::new(there, 443)),
        state,
        pid,
    }
}

fn endpoints() -> Vec<Endpoint> {
    let tcp = |port, state, pid| endpoint(Protocol::Tcp, port, Some(state), pid);
    let mut all = vec![
        tcp(135, TcpState::Listening, 4),
        tcp(3000, TcpState::Listening, 9100),
        tcp(8080, TcpState::Listening, 10236),
        endpoint(Protocol::Udp, 5353, None, 9104),
        endpoint(Protocol::Udp, 1900, None, 1188),
        tcp(50001, TcpState::TimeWait, 0),
        tcp(50002, TcpState::CloseWait, 5555),
    ];
    all.extend((0..40).map(|at| tcp(50100 + at, TcpState::Established, 9100)));
    all
}

fn read(screen: &Screen, read: Reading<Connections>) {
    let mut plain = list(&many(), 3);
    plain.facts.clear();
    screen.event(Event::Sample(PerfSample {
        at: screen.rig.tick(),
        processes: Some(Ok(plain)),
        totals: None,
        devices: Vec::new(),
        connections: Some(read),
    }));
}

fn take(endpoints: Vec<Endpoint>, incomplete: bool) -> Reading<Connections> {
    Ok(Connections {
        endpoints,
        incomplete,
    })
}

fn connections_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    fill(&screen);
    screen.key(&[Key::Control], "4");
    screen.both("conn-loading");
    read(&screen, take(Vec::new(), false));
    screen.both("conn-empty");
    read(&screen, take(endpoints(), false));
    screen.both("conn");
    screen.key(&[], Key::DownArrow);
    screen.key(&[], Key::DownArrow);
    screen.both("conn-selected");
    screen.draw("conn-selected-150", 960, 640, 1.5);
    screen.draw("conn-selected", 960, 640, 1.0);
    screen.click("conn-filter-listening");
    screen.both("conn-listening");
    screen.click("conn-filter-all");
    screen.key(&[Key::Control], "f");
    screen.key(&[], "8080");
    screen.both("conn-port");
    screen.key(&[], "9");
    screen.both("conn-no-match");
    screen.key(&[], Key::Escape);
    read(&screen, take(endpoints(), true));
    screen.both("conn-partly");
    screen.rig.window.modifiers(true, false);
    screen.settle();
    screen.both("conn-frozen");
    screen.key(&[Key::Control], "p");
    screen.both("conn-frozen-paused");
    screen.rig.window.modifiers(false, false);
    screen.key(&[Key::Control], "p");
    read(&screen, Err(Unavailable::Failed));
    screen.both("conn-failed");
}

fn holder(pid: u32, name: &str, kind: AppKind) -> Holder {
    Holder {
        user: FileUser {
            identity: identity(pid),
            name: name.to_owned(),
            kind,
        },
        image: "x.exe".to_owned(),
    }
}

fn check(screen: &Screen) -> u64 {
    screen.key(&[Key::Control], "o");
    let path = r"D:\Work\Projects\2026\Quarterly\Reports\Final drafts\annual report.docx";
    screen.event(Event::FileChosen(Ok(Some(path.into()))));
    let asked = screen.rig.calls().into_iter().rev().find_map(|c| match c {
        Call::FileUsers(check, _) => Some(check),
        _ => None,
    });
    asked.expect("asked")
}

fn answer(screen: &Screen, name: &str, result: Result<Vec<Holder>, FileUsersError>) {
    let check = check(screen);
    screen.event(Event::FileUsers(check, result));
    screen.both(name);
}

fn file_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    fill(&screen);
    let asked = check(&screen);
    screen.both("files-checking");
    let holders = vec![
        holder(10236, "Sample Writer", AppKind::App),
        holder(1188, "Sample Guard", AppKind::Service("guard".to_owned())),
        holder(812, "Client Server Runtime", AppKind::Critical),
    ];
    screen.event(Event::FileUsers(asked, Ok(holders)));
    screen.both("files-results");
    answer(&screen, "files-none", Ok(Vec::new()));
    answer(&screen, "files-folder", Err(FileUsersError::Folder));
    answer(&screen, "files-failed", Err(FileUsersError::Windows(29)));
}

fn tool_states(theme: &'static str) {
    let screen = Screen::new(theme, PerformanceTab::Processes);
    fill(&screen);
    screen.both("tools-toolbar");
    let mut hung = list(&many(), 3);
    for record in &mut hung.processes {
        record.not_responding = [9104, 10236].contains(&record.identity.pid);
    }
    screen.rig.processes(hung);
    screen.settle();
    screen.both("hung");
    screen.click("proc-row-10236");
    screen.key(&[], Key::Return);
    screen.event(Event::Details(identity(10236), Ok(super::details())));
    screen.both("hung-details");
    screen.key(&[], Key::Escape);
    screen.rig.window.modifiers(true, false);
    screen.settle();
    screen.both("frozen");
    screen.rig.window.modifiers(false, false);
    screen.settle();
    // set by hand: this platform's clock would run the real countdown out before the picture;
    // the window tests cover the countdown itself
    let data = screen.rig.window.ui().global::<ProcData<'_>>();
    data.set_find_state(FindState::Counting);
    data.set_find_text("Switch to the window… 5".into());
    data.set_find_hint("Esc cancels.".into());
    screen.settle();
    screen.both("find-countdown");
    data.set_find_state(FindState::Idle);
    data.set_find_hint("".into());
    screen.settle();
    let button = screen.rig.element("proc-find-window");
    let (at, size) = (button.absolute_position(), button.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let window = screen.rig.window.ui().window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    screen.settle();
    screen.both("find-drag");
    screen.rig.engine.1.borrow_mut().at_pointer = Some(Picked::Ghost);
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    screen.settle();
    screen.both("find-toast");
}

fn core_states(theme: &'static str) {
    for (name, count) in [("cores-12", 12_usize), ("cores-32", 32)] {
        std::thread::spawn(move || cores(theme, name, count))
            .join()
            .expect("rendered");
    }
}

fn cores(theme: &'static str, name: &str, count: usize) {
    let screen = Screen::with_classes(theme, classes(count));
    for step in 1..50 {
        let mut all = devices(step);
        all[0] = cpu(step, count);
        screen.rig.devices(all);
    }
    screen.settle();
    screen.both(&format!("{name}-total"));
    screen.click("perf-per-core");
    screen.both(name);
}

fn classes(count: usize) -> CoreClasses {
    let fast = count / 3;
    CoreClasses {
        processors: (0..count)
            .map(|at| LogicalProcessor {
                group: 0,
                number: at as u8,
                class: if at < fast {
                    CoreClass::Performance
                } else {
                    CoreClass::Efficiency
                },
            })
            .collect(),
        performance_cores: (fast / 2) as u32,
        efficiency_cores: (count - fast) as u32,
    }
}

renders! {
    connections_light => connections_states("light");
    connections_dark => connections_states("dark");
    files_light => file_states("light");
    files_dark => file_states("dark");
    tools_light => tool_states("light");
    tools_dark => tool_states("dark");
    cores_light => core_states("light");
    cores_dark => core_states("dark");
}
