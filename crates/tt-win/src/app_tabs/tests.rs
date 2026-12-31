//! Unit tests over a fake UIA tree plus worker cancellation, hang containment, and Debug privacy.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::logic::{
    CT_DATA_GRID, CT_DOCUMENT, CT_EDIT, CT_LIST, CT_MENU, CT_MENU_BAR, CT_STATUS_BAR, CT_TAB,
    CT_TAB_ITEM, CT_TABLE, CT_TOOL_BAR, CT_TREE, RawTab, TabTree, read_tabs,
    read_tabs_with_visited, select_tab, supports_for_os,
};
use super::worker::Tracker;
use super::{CancelToken, MAX_VISITED_NODES, StartRead, Tab, Tabs};

const CT_WINDOW: i32 = 50032;
const CT_PANE: i32 = 50033;

#[derive(Clone)]
struct FakeNode {
    control_type: i32,
    children: Vec<usize>,
    title: String,
    active: bool,
    runtime_id: Vec<i32>,
    default_ok: bool,
    select_ok: bool,
}

impl FakeNode {
    fn container(control_type: i32, children: Vec<usize>) -> Self {
        Self {
            control_type,
            children,
            title: String::new(),
            active: false,
            runtime_id: Vec::new(),
            default_ok: false,
            select_ok: false,
        }
    }

    fn tab_item(title: &str, active: bool, runtime_id: Vec<i32>) -> Self {
        Self {
            control_type: CT_TAB_ITEM,
            children: Vec::new(),
            title: title.to_owned(),
            active,
            runtime_id,
            default_ok: true,
            select_ok: true,
        }
    }
}

struct FakeTree {
    nodes: Vec<FakeNode>,
    parent_and_slot: Vec<Option<(usize, usize)>>,
    root: Option<usize>,
    control_type_visited: RefCell<Vec<usize>>,
    children_visited: RefCell<Vec<usize>>,
    cached_visited: RefCell<Vec<usize>>,
    default_calls: RefCell<Vec<usize>>,
    select_calls: RefCell<Vec<usize>>,
}

impl FakeTree {
    fn new(nodes: Vec<FakeNode>, root: usize) -> Self {
        let mut parent_and_slot = vec![None; nodes.len()];
        for (parent_idx, node) in nodes.iter().enumerate() {
            for (slot, &child_idx) in node.children.iter().enumerate() {
                if let Some(entry) = parent_and_slot.get_mut(child_idx) {
                    *entry = Some((parent_idx, slot));
                }
            }
        }
        Self {
            nodes,
            parent_and_slot,
            root: Some(root),
            control_type_visited: RefCell::new(Vec::new()),
            children_visited: RefCell::new(Vec::new()),
            cached_visited: RefCell::new(Vec::new()),
            default_calls: RefCell::new(Vec::new()),
            select_calls: RefCell::new(Vec::new()),
        }
    }
}

impl TabTree for FakeTree {
    type Node = usize;

    fn root(&self) -> Option<Self::Node> {
        self.root
    }

    fn control_type(&self, node: &Self::Node) -> Option<i32> {
        self.control_type_visited.borrow_mut().push(*node);
        self.nodes.get(*node).map(|n| n.control_type)
    }

    fn first_child(&self, node: &Self::Node) -> Option<Self::Node> {
        self.children_visited.borrow_mut().push(*node);
        self.nodes.get(*node)?.children.first().copied()
    }

    fn next_sibling(&self, node: &Self::Node) -> Option<Self::Node> {
        let (parent_idx, slot) = self.parent_and_slot.get(*node).copied().flatten()?;
        self.nodes.get(parent_idx)?.children.get(slot + 1).copied()
    }

    fn cached_tab_items(&self, container: &Self::Node) -> Vec<RawTab<Self::Node>> {
        self.cached_visited.borrow_mut().push(*container);
        let Some(parent) = self.nodes.get(*container) else {
            return Vec::new();
        };
        parent
            .children
            .iter()
            .filter_map(|&id| {
                let n = self.nodes.get(id)?;
                if n.control_type != CT_TAB_ITEM {
                    return None;
                }
                Some(RawTab {
                    node: id,
                    title: n.title.clone(),
                    active: n.active,
                    runtime_id: n.runtime_id.clone(),
                })
            })
            .collect()
    }

    fn activate_default(&self, node: &Self::Node) -> bool {
        self.default_calls.borrow_mut().push(*node);
        self.nodes.get(*node).is_some_and(|n| n.default_ok)
    }

    fn activate_select(&self, node: &Self::Node) -> bool {
        self.select_calls.borrow_mut().push(*node);
        self.nodes.get(*node).is_some_and(|n| n.select_ok)
    }
}

#[test]
fn supports_matches_names_paths_and_os_rules() {
    for name in [
        "chrome.exe",
        "CHROME",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        "msedge.exe",
        "Brave.EXE",
        "firefox.exe",
        "WindowsTerminal.exe",
        "windowsterminal",
    ] {
        assert!(supports_for_os(name, None, false), "should support {name}");
        assert!(supports_for_os(name, None, true), "should support {name}");
    }

    assert!(!supports_for_os("notepad.exe", None, false));
    assert!(supports_for_os("notepad.exe", None, true));

    assert!(!supports_for_os(
        "explorer.exe",
        Some("CabinetWClass"),
        false
    ));
    assert!(supports_for_os("explorer.exe", None, true));
    assert!(supports_for_os("explorer.exe", Some("CabinetWClass"), true));
    assert!(supports_for_os(
        r"C:\Windows\EXPLORER.EXE",
        Some("cabinetwclass"),
        true
    ));
    assert!(!supports_for_os(
        "explorer.exe",
        Some("Shell_TrayWnd"),
        true
    ));
    assert!(!supports_for_os("explorer.exe", Some("Progman"), true));

    for other in ["", "code.exe", "slack.exe", "cmd.exe", r"C:\Windows\"] {
        assert!(!supports_for_os(other, None, true), "must reject {other}");
    }
}

#[test]
fn skips_documents_everywhere() {
    // Root (0) -> [Document (1) -> [Tab (2) -> [TabItem (3), TabItem (4)]],
    //              Pane (5) -> [Tab (6) -> [Document (7) -> [TabItem (8)],
    //                                       Pane (9) -> [TabItem (10), TabItem (11)]]]]
    let nodes = vec![
        FakeNode::container(CT_WINDOW, vec![1, 5]),
        FakeNode::container(CT_DOCUMENT, vec![2]),
        FakeNode::container(CT_TAB, vec![3, 4]),
        FakeNode::tab_item("Web tab 1", true, vec![1, 1]),
        FakeNode::tab_item("Web tab 2", false, vec![1, 2]),
        FakeNode::container(CT_PANE, vec![6]),
        FakeNode::container(CT_TAB, vec![7, 9]),
        FakeNode::container(CT_DOCUMENT, vec![8]),
        FakeNode::tab_item("Inside doc", false, vec![7, 8]),
        FakeNode::container(CT_PANE, vec![10, 11]),
        FakeNode::tab_item("Real 1", true, vec![10]),
        FakeNode::tab_item("Real 2", false, vec![11]),
    ];
    let tree = FakeTree::new(nodes, 0);
    let tabs = read_tabs(&tree, || false);

    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.items[0].title, "Real 1");
    assert_eq!(tabs.items[1].title, "Real 2");
    assert!(!tabs.truncated);
    assert!(!tree.children_visited.borrow().contains(&1));
    assert!(!tree.children_visited.borrow().contains(&7));
    assert!(!tree.cached_visited.borrow().contains(&1));
    assert!(!tree.cached_visited.borrow().contains(&7));
}

#[test]
fn respects_depth_limit() {
    fn chain_with_tab_at(depth: usize) -> FakeTree {
        let mut nodes = Vec::new();
        for i in 0..depth {
            let ct = if i == 0 { CT_WINDOW } else { CT_PANE };
            nodes.push(FakeNode::container(ct, vec![i + 1]));
        }
        let tab_idx = depth;
        nodes.push(FakeNode::container(CT_TAB, vec![tab_idx + 1, tab_idx + 2]));
        nodes.push(FakeNode::tab_item("One", true, vec![1]));
        nodes.push(FakeNode::tab_item("Two", false, vec![2]));
        FakeTree::new(nodes, 0)
    }

    let at_ten = chain_with_tab_at(10);
    assert_eq!(read_tabs(&at_ten, || false).len(), 2);

    let at_eleven = chain_with_tab_at(11);
    assert!(read_tabs(&at_eleven, || false).is_empty());
}

#[test]
fn drops_empty_titles_keeps_verbatim_and_requires_at_least_two() {
    let nodes = vec![
        FakeNode::container(CT_WINDOW, vec![1]),
        FakeNode::container(CT_TAB, vec![2, 3, 4, 5]),
        FakeNode::tab_item("", false, vec![1]),
        FakeNode::tab_item("   \t ", false, vec![2]),
        FakeNode::tab_item("  Leading and trailing  ", true, vec![3]),
        FakeNode::tab_item("Second", false, vec![4]),
    ];
    let tabs = read_tabs(&FakeTree::new(nodes, 0), || false);
    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.items[0].title, "  Leading and trailing  ");
    assert!(tabs.items[0].active);
    assert_eq!(tabs.items[1].title, "Second");
    assert!(!tabs.truncated);

    // Only one non-empty tab -> counts as none.
    let single_nodes = vec![
        FakeNode::container(CT_WINDOW, vec![1]),
        FakeNode::container(CT_TAB, vec![2, 3]),
        FakeNode::tab_item("", false, vec![1]),
        FakeNode::tab_item("Only One", true, vec![2]),
    ];
    assert!(read_tabs(&FakeTree::new(single_nodes, 0), || false).is_empty());
}

#[test]
fn cut_list_without_active_tab_sets_truncated() {
    let nodes = vec![
        FakeNode::container(CT_WINDOW, vec![1]),
        FakeNode::container(CT_TAB, vec![2, 3, 4]),
        FakeNode::tab_item("Tab 1", false, vec![1]),
        FakeNode::tab_item("Tab 2", false, vec![2]),
        FakeNode::tab_item("Tab 3", false, vec![3]),
    ];
    let tabs = read_tabs(&FakeTree::new(nodes, 0), || false);
    assert_eq!(tabs.len(), 3);
    assert!(tabs.truncated);
}

#[test]
fn select_reidentifies_by_runtime_id_when_moved_and_renamed() {
    let before = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3]),
            FakeNode::tab_item("Alpha", true, vec![42, 1]),
            FakeNode::tab_item("Loading...", false, vec![42, 2]),
        ],
        0,
    );
    let chosen = read_tabs(&before, || false).items[1].clone();

    // Strip changed: new tab inserted first, chosen tab moved to index 2 and renamed.
    let after = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3, 4]),
            FakeNode::tab_item("New Tab", false, vec![42, 3]),
            FakeNode::tab_item("Alpha", true, vec![42, 1]),
            FakeNode::tab_item("Loaded Page", false, vec![42, 2]),
        ],
        0,
    );

    assert!(select_tab(&after, &chosen, || false));
    assert_eq!(*after.default_calls.borrow(), vec![4]);
    assert!(after.select_calls.borrow().is_empty());
}

#[test]
fn select_falls_back_from_default_action_to_selection_item() {
    let mut tab_b = FakeNode::tab_item("Beta", false, vec![7, 2]);
    tab_b.default_ok = false;
    tab_b.select_ok = true;

    let tree = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3]),
            FakeNode::tab_item("Alpha", true, vec![7, 1]),
            tab_b,
        ],
        0,
    );
    let chosen = read_tabs(&tree, || false).items[1].clone();

    assert!(select_tab(&tree, &chosen, || false));
    assert_eq!(*tree.default_calls.borrow(), vec![3]);
    assert_eq!(*tree.select_calls.borrow(), vec![3]);
}

#[test]
fn select_fallback_by_title_and_position_when_no_runtime_id() {
    let before = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3, 4]),
            FakeNode::tab_item("Home", true, vec![]),
            FakeNode::tab_item("Unique", false, vec![]),
            FakeNode::tab_item("Home", false, vec![]),
        ],
        0,
    );
    let read = read_tabs(&before, || false);
    let unique_tab = read.items[1].clone();
    let second_home = read.items[2].clone();

    // Unique title shifted by an inserted tab -> still certain.
    let shifted = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3, 4, 5]),
            FakeNode::tab_item("Extra", false, vec![]),
            FakeNode::tab_item("Home", true, vec![]),
            FakeNode::tab_item("Unique", false, vec![]),
            FakeNode::tab_item("Home", false, vec![]),
        ],
        0,
    );
    assert!(select_tab(&shifted, &unique_tab, || false));
    assert_eq!(*shifted.default_calls.borrow(), vec![4]);

    // Duplicate title on an unchanged strip -> exact index match is certain.
    let unchanged = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3, 4]),
            FakeNode::tab_item("Home", true, vec![]),
            FakeNode::tab_item("Unique", false, vec![]),
            FakeNode::tab_item("Home", false, vec![]),
        ],
        0,
    );
    assert!(select_tab(&unchanged, &second_home, || false));
    assert_eq!(*unchanged.default_calls.borrow(), vec![4]);

    // Duplicate title after strip length changed -> uncertain, must select nothing.
    assert!(!select_tab(&shifted, &second_home, || false));
    assert_eq!(shifted.default_calls.borrow().len(), 1);
    assert!(shifted.select_calls.borrow().is_empty());
}

#[test]
fn select_refuses_wrong_tab_when_runtime_id_is_gone() {
    let before = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3]),
            FakeNode::tab_item("Docs", true, vec![1, 1]),
            FakeNode::tab_item("Docs", false, vec![1, 2]),
        ],
        0,
    );
    let chosen = read_tabs(&before, || false).items[1].clone();

    // Chosen tab (rid [1, 2]) was closed; only [1, 1] with the same title remains.
    let after = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2]),
            FakeNode::tab_item("Docs", true, vec![1, 1]),
        ],
        0,
    );

    assert!(!select_tab(&after, &chosen, || false));
    assert!(after.default_calls.borrow().is_empty());
    assert!(after.select_calls.borrow().is_empty());
}

#[test]
fn cancelled_token_drops_late_result_and_skips_select() {
    let tracker = Tracker::new();
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let gate = Arc::new(Barrier::new(2));
    let delivered = Arc::new(AtomicBool::new(false));
    let token = CancelToken::new();

    let gate_bg = Arc::clone(&gate);
    let delivered_cb = Arc::clone(&delivered);
    let started = tracker.run_read_async(
        101,
        1001,
        token.clone(),
        move |_| {
            let _ = entered_tx.send(());
            gate_bg.wait();
            42usize
        },
        move |_| {
            delivered_cb.store(true, Ordering::SeqCst);
        },
    );
    assert_eq!(started, StartRead::Started);

    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("worker entered job");
    token.cancel();
    gate.wait();
    thread::sleep(Duration::from_millis(30));
    assert!(!delivered.load(Ordering::SeqCst));

    // Also verify select_tab does not activate when cancelled before activation.
    let tree = FakeTree::new(
        vec![
            FakeNode::container(CT_WINDOW, vec![1]),
            FakeNode::container(CT_TAB, vec![2, 3]),
            FakeNode::tab_item("A", true, vec![1]),
            FakeNode::tab_item("B", false, vec![2]),
        ],
        0,
    );
    let chosen = read_tabs(&tree, || false).items[1].clone();
    assert!(!select_tab(&tree, &chosen, || true));
    assert!(tree.default_calls.borrow().is_empty());
    assert!(tree.select_calls.borrow().is_empty());
}

#[test]
fn slow_read_still_delivers_while_caller_waits() {
    let tracker = Tracker::new();
    let token = CancelToken::new();
    let (tx, rx) = mpsc::sync_channel(1);
    assert_eq!(
        tracker.run_read_async(
            102,
            1002,
            token,
            |_| {
                thread::sleep(Duration::from_millis(300));
                99usize
            },
            move |v| {
                let _ = tx.send(v);
            },
        ),
        StartRead::Started
    );
    let got = rx
        .recv_timeout(Duration::from_secs(2))
        .expect("slow result while waiting");
    assert_eq!(got, 99);
}

#[test]
fn stuck_call_blocks_only_its_own_process_and_recovers() {
    let tracker = Tracker::new();
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let ran_second_same_pid = Arc::new(AtomicUsize::new(0));

    let gate_bg = Arc::clone(&gate);
    // Start a call that stays stuck past timeout on PID 500, window 5001.
    let timed_out = tracker.run_sync(500, 5001, Duration::from_millis(80), move |_| {
        let _ = entered_tx.send(());
        let (lock, cvar) = &*gate_bg;
        let mut done = lock.lock().expect("lock");
        while !*done {
            done = cvar.wait(done).expect("condvar");
        }
        1u32
    });
    assert!(timed_out.is_none());
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("stuck worker started");

    // Same window AND another window of the same PID must be refused immediately.
    let counter = Arc::clone(&ran_second_same_pid);
    assert!(
        tracker
            .run_sync(500, 5001, Duration::from_millis(20), move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
                2u32
            })
            .is_none()
    );
    let counter2 = Arc::clone(&ran_second_same_pid);
    assert!(
        tracker
            .run_sync(500, 5002, Duration::from_millis(20), move |_| {
                counter2.fetch_add(1, Ordering::SeqCst);
                3u32
            })
            .is_none()
    );
    assert_eq!(ran_second_same_pid.load(Ordering::SeqCst), 0);

    // A different process (PID 600) must NOT be blocked at all.
    let other = tracker.run_sync(600, 6001, Duration::from_millis(500), |_| 77u32);
    assert_eq!(other, Some(77));

    // Unblock the stuck thread and verify PID 500 recovers once it exits.
    {
        let (lock, cvar) = &*gate;
        let mut done = lock.lock().expect("lock");
        *done = true;
        cvar.notify_all();
    }
    let mut recovered = false;
    for _ in 0..40 {
        if tracker.run_sync(500, 5001, Duration::from_millis(200), |_| 88u32) == Some(88) {
            recovered = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(recovered, "PID slot should recover after stuck call exits");
}

#[test]
fn limit_token_drops_late_result_automatically() {
    let tracker = Tracker::new();
    let delivered = Arc::new(AtomicBool::new(false));
    let delivered_cb = Arc::clone(&delivered);
    let token = CancelToken::with_limit(Duration::from_millis(40));

    assert_eq!(
        tracker.run_read_async(
            103,
            1003,
            token,
            |_| {
                thread::sleep(Duration::from_millis(100));
                55usize
            },
            move |_| {
                delivered_cb.store(true, Ordering::SeqCst);
            },
        ),
        StartRead::Started
    );

    thread::sleep(Duration::from_millis(160));
    assert!(!delivered.load(Ordering::SeqCst));
}

#[test]
fn debug_prints_counts_only_and_hides_titles() {
    let secret = "CONFIDENTIAL-PAYROLL-99421";
    let tab = Tab {
        title: secret.to_owned(),
        active: true,
        runtime_id: vec![1, 2, 3],
        index: 0,
        strip_len: 2,
        title_unique: true,
    };
    let tabs = Tabs {
        items: vec![
            tab.clone(),
            Tab {
                title: "PRIVATE-MEDICAL-88123".to_owned(),
                active: false,
                runtime_id: vec![1, 2, 4],
                index: 1,
                strip_len: 2,
                title_unique: true,
            },
        ],
        truncated: false,
    };

    let tab_dbg = format!("{tab:?} {tab:#?}");
    let tabs_dbg = format!("{tabs:?} {tabs:#?}");
    let token_dbg = format!("{:?}", CancelToken::new());

    assert!(!tab_dbg.contains(secret), "Tab Debug leaked title");
    assert!(!tabs_dbg.contains(secret), "Tabs Debug leaked title");
    assert!(
        !tabs_dbg.contains("PRIVATE-MEDICAL-88123"),
        "Tabs Debug leaked second title"
    );
    assert!(tabs_dbg.contains("count"));
    assert!(tabs_dbg.contains('2'));
    assert!(token_dbg.contains("CancelToken"));
}

#[test]
fn huge_list_and_other_skipped_controls_beside_strip_are_not_visited() {
    // Build a Window containing every skipped control type (including a 1,000-item List
    // like File Explorer's file list) right beside the real Tab strip.
    let mut nodes = vec![FakeNode::container(CT_WINDOW, Vec::new())];
    let skipped_types = [
        CT_LIST,
        CT_DATA_GRID,
        CT_TABLE,
        CT_TREE,
        CT_MENU,
        CT_MENU_BAR,
        CT_TOOL_BAR,
        CT_STATUS_BAR,
        CT_EDIT,
    ];
    let mut skipped_roots = Vec::new();
    let mut forbidden_descendants = Vec::new();

    for (idx, &ct) in skipped_types.iter().enumerate() {
        let container_id = nodes.len();
        nodes.push(FakeNode::container(ct, Vec::new()));
        nodes[0].children.push(container_id);
        skipped_roots.push(container_id);

        let child_count = if idx == 0 { 1_000 } else { 3 };
        let mut child_ids = Vec::with_capacity(child_count);
        for _ in 0..child_count {
            let child_id = nodes.len();
            nodes.push(FakeNode::container(CT_PANE, Vec::new()));
            child_ids.push(child_id);
            forbidden_descendants.push(child_id);
        }
        nodes[container_id].children = child_ids;
    }

    let tab_id = nodes.len();
    let t1 = tab_id + 1;
    let t2 = tab_id + 2;
    nodes.push(FakeNode::container(CT_TAB, vec![t1, t2]));
    nodes.push(FakeNode::tab_item("Folder A", true, vec![10]));
    nodes.push(FakeNode::tab_item("Folder B", false, vec![11]));
    nodes[0].children.push(tab_id);

    let tree = FakeTree::new(nodes, 0);
    let (tabs, visited) = read_tabs_with_visited(&tree, || false);

    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.items[0].title, "Folder A");
    assert_eq!(tabs.items[1].title, "Folder B");
    assert!(visited < 20, "expected small visited count, got {visited}");

    let descended = tree.children_visited.borrow();
    for &id in &skipped_roots {
        assert!(
            !descended.contains(&id),
            "must never descend into skipped control node {id}"
        );
    }
    let inspected = tree.control_type_visited.borrow();
    for &id in &forbidden_descendants {
        assert!(
            !inspected.contains(&id),
            "must never visit descendant {id} of a skipped control"
        );
    }
}

#[test]
fn visited_node_limit_ends_search_with_no_tabs() {
    // Place MAX_VISITED_NODES + 10 plain panes before a Tab container at depth 1.
    let mut nodes = vec![FakeNode::container(CT_WINDOW, Vec::new())];
    for _ in 0..(MAX_VISITED_NODES + 10) {
        let id = nodes.len();
        nodes.push(FakeNode::container(CT_PANE, Vec::new()));
        nodes[0].children.push(id);
    }
    let tab_id = nodes.len();
    nodes.push(FakeNode::container(CT_TAB, vec![tab_id + 1, tab_id + 2]));
    nodes.push(FakeNode::tab_item("Too Far 1", true, vec![1]));
    nodes.push(FakeNode::tab_item("Too Far 2", false, vec![2]));
    nodes[0].children.push(tab_id);

    let tree = FakeTree::new(nodes, 0);
    let (tabs, visited) = read_tabs_with_visited(&tree, || false);

    assert!(tabs.is_empty());
    assert_eq!(visited, MAX_VISITED_NODES);
    assert!(!tree.control_type_visited.borrow().contains(&tab_id));
}

#[test]
fn cancelling_mid_walk_stops_search() {
    let mut nodes = vec![FakeNode::container(CT_WINDOW, Vec::new())];
    for _ in 0..20 {
        let id = nodes.len();
        nodes.push(FakeNode::container(CT_PANE, Vec::new()));
        nodes[0].children.push(id);
    }
    let tab_id = nodes.len();
    nodes.push(FakeNode::container(CT_TAB, vec![tab_id + 1, tab_id + 2]));
    nodes.push(FakeNode::tab_item("Late 1", true, vec![1]));
    nodes.push(FakeNode::tab_item("Late 2", false, vec![2]));
    nodes[0].children.push(tab_id);

    let tree = FakeTree::new(nodes, 0);
    let token = CancelToken::new();
    let seen = AtomicUsize::new(0);
    let (tabs, visited) = read_tabs_with_visited(&tree, || {
        if seen.fetch_add(1, Ordering::SeqCst) >= 4 {
            token.cancel();
        }
        token.is_cancelled()
    });

    assert!(tabs.is_empty());
    assert!(visited <= 5, "walk should stop promptly, visited {visited}");
    assert!(!tree.control_type_visited.borrow().contains(&tab_id));
}

#[test]
fn strip_behind_empty_first_container_is_found_and_bfs_stops_lazily() {
    // Window (0) -> [Empty Tab (1), Single-item Tab (2 -> [3]), Real Tab (4 -> [5, 6]),
    //                Unvisited Trailing Pane (7 -> [8])]
    let nodes = vec![
        FakeNode::container(CT_WINDOW, vec![1, 2, 4, 7]),
        FakeNode::container(CT_TAB, vec![]),
        FakeNode::container(CT_TAB, vec![3]),
        FakeNode::tab_item("Only One", true, vec![1]),
        FakeNode::container(CT_TAB, vec![5, 6]),
        FakeNode::tab_item("Real 1", true, vec![2]),
        FakeNode::tab_item("Real 2", false, vec![3]),
        FakeNode::container(CT_PANE, vec![8]),
        FakeNode::container(CT_PANE, vec![]),
    ];
    let tree = FakeTree::new(nodes, 0);
    let tabs = read_tabs(&tree, || false);

    assert_eq!(tabs.len(), 2);
    assert_eq!(tabs.items[0].title, "Real 1");
    assert_eq!(tabs.items[1].title, "Real 2");
    assert!(
        !tree.control_type_visited.borrow().contains(&7),
        "lazy sibling walk must stop before inspecting trailing sibling 7"
    );
}

#[test]
fn select_waits_for_finishing_read_ahead_of_new_reads_without_blocking_caller() {
    let tracker = Tracker::new();
    let (read_entered_tx, read_entered_rx) = mpsc::sync_channel(1);
    let read_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let read_token = CancelToken::new();

    // 1. Start a read on Chrome PID 700, window 7002 (second Chrome window).
    let gate_bg = Arc::clone(&read_gate);
    assert_eq!(
        tracker.run_read_async(
            700,
            7002,
            read_token.clone(),
            move |_| {
                let _ = read_entered_tx.send(());
                let (lock, cvar) = &*gate_bg;
                let mut done = lock.lock().expect("lock");
                while !*done {
                    done = cvar.wait(done).expect("condvar");
                }
                1u32
            },
            |_| {},
        ),
        StartRead::Started
    );
    read_entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("read entered");

    // 2. User releases keys on a tab of Chrome window 7001 (same PID 700) while window 7002's
    //    read is still winding down. Cancel the read and fire select_async; caller must NOT block.
    read_token.cancel();
    let (sel_tx, sel_rx) = mpsc::sync_channel(1);
    let t0 = Instant::now();
    let started = tracker.run_select_async(
        700,
        7001,
        CancelToken::with_limit(Duration::from_millis(500)),
        |tok| !tok.is_cancelled(),
        move |ok| {
            let _ = sel_tx.send(ok);
        },
    );
    assert!(started);
    assert!(
        t0.elapsed() < Duration::from_millis(50),
        "select_async must return immediately without waiting on caller thread"
    );

    // 3. Another read trying to start for the same PID while select is waiting must get Busy.
    assert_eq!(
        tracker.run_read_async(700, 7003, CancelToken::new(), |_| 0u32, |_| {}),
        StartRead::Busy
    );

    // 4. Release the read: the waiting select must acquire the slot and select the tab.
    {
        let (lock, cvar) = &*read_gate;
        *lock.lock().expect("lock") = true;
        cvar.notify_all();
    }
    let selected = sel_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("select delivered");
    assert!(
        selected,
        "waiting select must run and succeed once read ends"
    );
}

#[test]
fn select_gives_up_at_limit_when_read_hangs() {
    let tracker = Tracker::new();
    let (read_entered_tx, read_entered_rx) = mpsc::sync_channel(1);
    let hang_gate = Arc::new((Mutex::new(false), Condvar::new()));

    // Start a hung read on PID 710.
    let gate_bg = Arc::clone(&hang_gate);
    assert_eq!(
        tracker.run_read_async(
            710,
            7101,
            CancelToken::new(),
            move |_| {
                let _ = read_entered_tx.send(());
                let (lock, cvar) = &*gate_bg;
                let mut done = lock.lock().expect("lock");
                while !*done {
                    done = cvar.wait(done).expect("condvar");
                }
                0u32
            },
            |_| {},
        ),
        StartRead::Started
    );
    read_entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("hung read entered");

    // Queue select with a 90 ms limit: it must give up around 90 ms without ever running job.
    let ran_job = Arc::new(AtomicBool::new(false));
    let ran_job_bg = Arc::clone(&ran_job);
    let (tx, rx) = mpsc::sync_channel::<bool>(1);
    let t0 = Instant::now();
    assert!(tracker.run_select_async(
        710,
        7102,
        CancelToken::with_limit(Duration::from_millis(90)),
        move |_| {
            ran_job_bg.store(true, Ordering::SeqCst);
            true
        },
        move |ok| {
            let _ = tx.send(ok);
        },
    ));

    // When the select worker gives up at its limit, `on_done` (and `tx`) drops cleanly.
    let recv = rx.recv_timeout(Duration::from_secs(2));
    let elapsed = t0.elapsed();
    assert!(
        matches!(recv, Err(mpsc::RecvTimeoutError::Disconnected)),
        "select must give up without invoking callback, got {recv:?}"
    );
    assert!(
        elapsed >= Duration::from_millis(75) && elapsed < Duration::from_millis(400),
        "select must give up near its 90 ms limit, took {elapsed:?}"
    );
    assert!(
        !ran_job.load(Ordering::SeqCst),
        "switch job must never start after limit"
    );

    // Clean up hung worker thread.
    {
        let (lock, cvar) = &*hang_gate;
        *lock.lock().expect("lock") = true;
        cvar.notify_all();
    }
}

#[test]
fn two_selects_in_a_row_last_one_wins() {
    // Case A: Both selects arrive while a read is holding the process slot.
    let tracker = Tracker::new();
    let (read_entered_tx, read_entered_rx) = mpsc::sync_channel(1);
    let read_gate = Arc::new((Mutex::new(false), Condvar::new()));

    let gate_bg = Arc::clone(&read_gate);
    assert_eq!(
        tracker.run_read_async(
            720,
            7201,
            CancelToken::new(),
            move |_| {
                let _ = read_entered_tx.send(());
                let (lock, cvar) = &*gate_bg;
                let mut done = lock.lock().expect("lock");
                while !*done {
                    done = cvar.wait(done).expect("condvar");
                }
                0u32
            },
            |_| {},
        ),
        StartRead::Started
    );
    read_entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("read entered");

    let executed = Arc::new(Mutex::new(Vec::<usize>::new()));
    let exec1 = Arc::clone(&executed);
    let (tx1, rx1) = mpsc::sync_channel(1);
    assert!(tracker.run_select_async(
        720,
        7201,
        CancelToken::with_limit(Duration::from_millis(500)),
        move |tok| {
            if tok.is_cancelled() {
                return false;
            }
            exec1.lock().expect("lock").push(1);
            true
        },
        move |ok| {
            let _ = tx1.send(ok);
        },
    ));

    let exec2 = Arc::clone(&executed);
    let (tx2, rx2) = mpsc::sync_channel(1);
    assert!(tracker.run_select_async(
        720,
        7201,
        CancelToken::with_limit(Duration::from_millis(500)),
        move |tok| {
            if tok.is_cancelled() {
                return false;
            }
            exec2.lock().expect("lock").push(2);
            true
        },
        move |ok| {
            let _ = tx2.send(ok);
        },
    ));

    // Unblock the read: select 1 was superseded and must not run; select 2 must win.
    {
        let (lock, cvar) = &*read_gate;
        *lock.lock().expect("lock") = true;
        cvar.notify_all();
    }

    assert!(rx2.recv_timeout(Duration::from_secs(2)).expect("select 2"));
    assert!(matches!(
        rx1.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
    assert_eq!(*executed.lock().expect("lock"), vec![2]);

    // Case B: Select 1 is already running when select 2 arrives -> select 1's token is
    // cancelled and select 2 runs last and wins.
    let (sel1_entered_tx, sel1_entered_rx) = mpsc::sync_channel(1);
    let sel1_gate = Arc::new((Mutex::new(false), Condvar::new()));
    let order = Arc::new(Mutex::new(Vec::<usize>::new()));
    let sel1_cancelled_inside = Arc::new(AtomicBool::new(false));

    let sel1_gate_bg = Arc::clone(&sel1_gate);
    let order1 = Arc::clone(&order);
    let cancelled1 = Arc::clone(&sel1_cancelled_inside);
    assert!(tracker.run_select_async(
        721,
        7211,
        CancelToken::with_limit(Duration::from_millis(500)),
        move |tok| {
            let _ = sel1_entered_tx.send(());
            let (lock, cvar) = &*sel1_gate_bg;
            let mut done = lock.lock().expect("lock");
            while !*done {
                done = cvar.wait(done).expect("condvar");
            }
            if tok.is_cancelled() {
                cancelled1.store(true, Ordering::SeqCst);
                return false;
            }
            order1.lock().expect("lock").push(1);
            true
        },
        |_| {},
    ));
    sel1_entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("select 1 running");

    let order2 = Arc::clone(&order);
    let (tx_last, rx_last) = mpsc::sync_channel(1);
    assert!(tracker.run_select_async(
        721,
        7211,
        CancelToken::with_limit(Duration::from_millis(500)),
        move |tok| {
            if tok.is_cancelled() {
                return false;
            }
            order2.lock().expect("lock").push(2);
            true
        },
        move |ok| {
            let _ = tx_last.send(ok);
        },
    ));

    // Release select 1: it sees its token was cancelled by select 2, skips activation,
    // and select 2 acquires the slot and wins.
    {
        let (lock, cvar) = &*sel1_gate;
        *lock.lock().expect("lock") = true;
        cvar.notify_all();
    }
    assert!(
        rx_last
            .recv_timeout(Duration::from_secs(2))
            .expect("select 2")
    );
    assert!(sel1_cancelled_inside.load(Ordering::SeqCst));
    assert_eq!(*order.lock().expect("lock"), vec![2]);
}

#[test]
fn start_read_distinguishes_busy_from_not_possible() {
    // Invalid HWND (0) -> NotPossible.
    assert_eq!(
        super::read_async(0, CancelToken::new(), |_| {}),
        StartRead::NotPossible
    );

    // Pre-cancelled token -> NotPossible.
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let tracker = Tracker::new();
    assert_eq!(
        tracker.run_read_async(730, 7301, cancelled, |_| 0u32, |_| {}),
        StartRead::NotPossible
    );

    // Active read on PID 730 -> second read on same PID returns Busy.
    let (entered_tx, entered_rx) = mpsc::sync_channel(1);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let gate_bg = Arc::clone(&gate);
    assert_eq!(
        tracker.run_read_async(
            730,
            7301,
            CancelToken::new(),
            move |_| {
                let _ = entered_tx.send(());
                let (lock, cvar) = &*gate_bg;
                let mut done = lock.lock().expect("lock");
                while !*done {
                    done = cvar.wait(done).expect("condvar");
                }
                0u32
            },
            |_| {},
        ),
        StartRead::Started
    );
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("read entered");
    assert_eq!(
        tracker.run_read_async(730, 7302, CancelToken::new(), |_| 0u32, |_| {}),
        StartRead::Busy
    );
    {
        let (lock, cvar) = &*gate;
        *lock.lock().expect("lock") = true;
        cvar.notify_all();
    }
}
