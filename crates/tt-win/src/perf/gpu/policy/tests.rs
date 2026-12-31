use super::*;

const IGPU: Target = Target {
    devnode: 1,
    luid: Some(10),
    nvidia: false,
    no_nvml: false,
    pci: None,
};
const DGPU: Target = Target {
    devnode: 2,
    luid: Some(20),
    nvidia: true,
    no_nvml: false,
    pci: None,
};

struct Power(HashMap<u32, Option<bool>>);

impl PowerSource for Power {
    fn in_d0(&mut self, devnode: u32) -> Option<bool> {
        self.0.get(&devnode).copied().flatten()
    }
}

#[derive(Default)]
struct Counting {
    queried: Vec<(u32, bool)>,
    shutdowns: u32,
}

impl Vendor for Counting {
    fn query(&mut self, target: &Target, nvml: bool) -> Values {
        self.queried.push((target.devnode, nvml));
        Values::missing(Unavailable::NotReported)
    }

    fn shut_down_nvml(&mut self) {
        self.shutdowns += 1;
    }
}

struct Case {
    dgpu_state: Option<bool>,
    details: u64,
    display: Option<u64>,
    loaded_ago: Option<u64>,
}

fn run(case: Case) -> (Vec<Access>, Counting) {
    let start = Instant::now();
    let now = start + Duration::from_secs(60);
    let mut activity = Activity::default();
    if let Some(ago) = case.loaded_ago {
        activity.note(
            &HashSet::from([case.details]),
            now - Duration::from_secs(ago),
        );
    }
    let mut vendor = Counting::default();
    let polled = poll(
        &[IGPU, DGPU],
        &[case.details],
        &mut Power(HashMap::from([(1, Some(true)), (2, case.dgpu_state)])),
        &mut || case.display.into_iter().collect(),
        &activity,
        now,
        &mut vendor,
    );
    (polled.into_iter().map(|p| p.0).collect(), vendor)
}

#[test]
fn a_sleeping_gpu_is_never_queried_even_with_load_and_a_display() {
    let (access, vendor) = run(Case {
        dgpu_state: Some(false),
        details: 20,
        display: Some(20),
        loaded_ago: Some(0),
    });
    assert_eq!(access[1], Access::Asleep);
    assert!(vendor.queried.is_empty());
    assert_eq!(vendor.shutdowns, 1);
}

#[test]
fn an_unreadable_power_state_is_not_queried() {
    let (access, vendor) = run(Case {
        dgpu_state: None,
        details: 20,
        display: Some(20),
        loaded_ago: Some(0),
    });
    assert_eq!(access[1], Access::Closed);
    assert!(vendor.queried.is_empty());
}

#[test]
fn an_awake_idle_gpu_without_a_display_is_left_alone() {
    let (access, vendor) = run(Case {
        dgpu_state: Some(true),
        details: 20,
        display: Some(10),
        loaded_ago: Some(11),
    });
    assert_eq!(access[1], Access::Idle);
    assert!(vendor.queried.is_empty());
    assert_eq!(vendor.shutdowns, 1);
}

#[test]
fn a_display_or_recent_load_allows_the_query() {
    for (display, loaded_ago) in [(Some(20), None), (None, Some(10))] {
        let (access, vendor) = run(Case {
            dgpu_state: Some(true),
            details: 20,
            display,
            loaded_ago,
        });
        assert_eq!(access[1], Access::Query);
        assert_eq!(vendor.queried, [(2, true)]);
        assert_eq!(vendor.shutdowns, 0);
    }
}

#[test]
fn another_gpu_is_read_without_nvml_while_the_nvidia_one_sleeps() {
    let (_, vendor) = run(Case {
        dgpu_state: Some(false),
        details: 10,
        display: Some(10),
        loaded_ago: None,
    });
    assert_eq!(vendor.queried, [(1, false)]);
    assert_eq!(vendor.shutdowns, 1);
}

#[test]
fn a_gpu_without_a_luid_is_never_queried() {
    let target = Target { luid: None, ..DGPU };
    let mut vendor = Counting::default();
    poll(
        &[target],
        &[target.id()],
        &mut Power(HashMap::from([(2, Some(true))])),
        &mut HashSet::new,
        &Activity::default(),
        Instant::now(),
        &mut vendor,
    );
    assert!(vendor.queried.is_empty());
}

#[test]
fn a_gpu_with_a_bad_driver_is_asked_without_nvml() {
    let bad = Target {
        no_nvml: true,
        ..DGPU
    };
    let mut vendor = Counting::default();
    poll(
        &[bad],
        &[20],
        &mut Power(HashMap::from([(2, Some(true))])),
        &mut || HashSet::from([20]),
        &Activity::default(),
        Instant::now(),
        &mut vendor,
    );
    assert_eq!(vendor.queried, [(2, false)]);
    assert_eq!(vendor.shutdowns, 1);
}
