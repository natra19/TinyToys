use std::sync::mpsc;

use super::*;
use crate::sampler::Hub;

/// Real sources and a real snapshot; only reads.
#[test]
fn a_demand_brings_a_sample_and_shutdown_silences_the_threads() {
    let (replies_in, replies) = mpsc::channel();
    let report: Report = Arc::new(move |reply| {
        let _ = replies_in.send(reply);
    });
    let live = Live::start(report, Restores::default(), Rc::new(Hub::windows())).unwrap();
    let demand = Demand {
        processes: true,
        ..Demand::default()
    };
    live.watch(demand, Duration::from_secs(60));
    let reply = replies.recv_timeout(Duration::from_secs(60)).unwrap();
    let Some(Event::Sample(sample)) = live.event(reply) else {
        panic!("no sample");
    };
    let list = sample.processes.unwrap().unwrap();
    let own = std::process::id();
    assert!(list.processes.iter().any(|r| r.identity.pid == own));
    assert!(!list.facts.is_empty());
    live.shutdown();
    live.sample_now();
    live.read_details(list.processes[0].identity);
    assert!(replies.recv_timeout(Duration::from_millis(200)).is_err());
}

#[test]
fn a_reply_prints_no_names() {
    let process = ProcessIdentity::default();
    let reply = Reply::EndReady(3, vec![(process, "SENTINEL".to_owned())]);
    assert_eq!(format!("{reply:?}"), "EndReady(3, 1 processes)");
    let reply = Reply::Icon("SENTINEL".into(), None);
    assert_eq!(format!("{reply:?}"), "Icon");
}
