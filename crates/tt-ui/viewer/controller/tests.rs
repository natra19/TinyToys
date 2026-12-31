use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use slint::platform::Key;
use slint::{Model, SharedString};
use unicode_segmentation::UnicodeSegmentation;

use super::*;
use crate::ui::{ViewRow, ViewerEvent, ViewerEventKind};
use crate::viewer::{
    Cell, Content, Document, Entry, Language, Layout, ListSource, Mark, Node, Row, RowSource, Side,
};

/// One character is 10 px in these tests, so a plain view of `74 + 10 * n` px has `n` columns.
const CELL: f32 = 10.0;

struct Fixture {
    viewer: Viewer,
    copied: Rc<RefCell<Vec<String>>>,
}

fn document(text: &str) -> Document {
    Document::new(Arc::from(text), Language::Plain, &AtomicBool::new(false)).expect("document")
}

fn event(kind: ViewerEventKind) -> ViewerEvent {
    ViewerEvent {
        kind,
        ..ViewerEvent::default()
    }
}

impl Fixture {
    fn new(content: Content, width: f32) -> Self {
        let viewer = Viewer::new("Result");
        let copied = Rc::new(RefCell::new(Vec::new()));
        let sink = copied.clone();
        viewer.on_copy(move |text| sink.borrow_mut().push(text));
        viewer.set_content(Some(content));
        let fixture = Self { viewer, copied };
        fixture.resize(width, 200.0);
        fixture
    }

    fn plain(text: &str, columns: usize) -> Self {
        Self::new(Content::plain(document(text)), 74.0 + CELL * columns as f32)
    }

    fn resize(&self, width: f32, height: f32) {
        self.viewer.event(ViewerEvent {
            x: width,
            y: height,
            cell: CELL,
            ..event(ViewerEventKind::Geometry)
        });
    }

    fn key_with(&self, key: impl Into<SharedString>, shift: bool, ctrl: bool) -> bool {
        self.viewer.event(ViewerEvent {
            text: key.into(),
            shift,
            ctrl,
            ..event(ViewerEventKind::Key)
        })
    }

    fn key(&self, key: Key) -> bool {
        self.key_with(key, false, false)
    }

    fn pointer(&self, kind: ViewerEventKind, x: f32, y: f32) {
        self.viewer.event(ViewerEvent {
            x,
            y,
            ..event(kind)
        });
    }

    /// Press at column `column` of visual row `row` of the view.
    fn press(&self, row: usize, column: f32) {
        self.pointer(
            ViewerEventKind::Press,
            62.0 + column * CELL,
            row as f32 * 20.0 + 10.0 - self.scroll(),
        );
    }

    fn copy(&self) -> String {
        assert!(self.key_with("c", false, true));
        self.copied.borrow_mut().pop().expect("a copy")
    }

    fn scroll(&self) -> f32 {
        self.viewer.view().scroll
    }

    fn rows(&self) -> Vec<ViewRow> {
        self.viewer.view().rows.iter().collect()
    }
}

fn text_of(cell: &crate::ui::ViewCell) -> String {
    cell.runs.iter().map(|r| r.text.to_string()).collect()
}

const MIXED: &str = "first line\r\n\ttabbed\tline that wraps a few times over\r\n漢字かな混じりの長い行です漢字かな混じり\r\n😀 emoji 👨\u{200d}👩\u{200d}👧 and e\u{301} marks 🇻🇳\r\n\r\nlast\u{1}line\r\n";

/// The characters of `MIXED` from `start`, `count` graphemes (CRLF is one).
fn source(start: usize, count: usize) -> String {
    // the final line break is copied only with everything
    MIXED[start..MIXED.len() - 2]
        .graphemes(true)
        .take(count)
        .collect()
}

#[test]
fn copy_equals_the_source_slice_across_wraps_tabs_cjk_emoji_and_crlf() {
    let fixture = Fixture::plain(MIXED, 9);
    let lines: Vec<&str> = MIXED.split("\r\n").collect();
    let mut offset = 0;
    for (line, text) in lines.iter().enumerate().take(6) {
        for column in [0, 1, 3] {
            let Some((byte, _)) = text.char_indices().nth(column) else {
                continue;
            };
            for count in [1, 5, 14, 60] {
                fixture.viewer.reveal(Side::Left, line as u32, column);
                for _ in 0..count {
                    fixture.key_with(Key::RightArrow, true, false);
                }
                assert_eq!(
                    fixture.copy(),
                    source(offset + byte, count),
                    "line {line} column {column} count {count}"
                );
            }
        }
        offset += text.len() + 2;
    }
}

#[test]
fn select_all_copies_the_whole_text_and_nothing_selected_copies_the_line() {
    let fixture = Fixture::plain(MIXED, 9);
    fixture.key_with("a", false, true);
    assert_eq!(fixture.copy(), MIXED);
    fixture.viewer.reveal(Side::Left, 1, 4);
    assert_eq!(fixture.copy(), "\ttabbed\tline that wraps a few times over");
}

#[test]
fn a_drag_over_wrapped_rows_copies_without_breaks() {
    let fixture = Fixture::plain("abcdefghijklmnop\nqrs\n", 5);
    fixture.press(0, 2.0);
    fixture.pointer(ViewerEventKind::Drag, 62.0 + 2.0 * CELL, 90.0);
    assert_eq!(fixture.copy(), "cdefghijklmnop\nqr");
    // shift and a click moves the end
    fixture.viewer.event(ViewerEvent {
        x: 62.0 + 4.0 * CELL,
        y: 30.0,
        shift: true,
        ..event(ViewerEventKind::Press)
    });
    assert_eq!(fixture.copy(), "cdefghi");
}

#[test]
fn up_and_down_keep_the_column_and_home_and_end_stay_on_the_row() {
    let fixture = Fixture::plain("abcdefgh\nx\nabcdefgh", 6);
    fixture.viewer.reveal(Side::Left, 0, 4);
    for _ in 0..3 {
        fixture.key(Key::DownArrow);
    }
    fixture.key_with(Key::RightArrow, true, false);
    assert_eq!(fixture.copy(), "e");
    fixture.viewer.reveal(Side::Left, 0, 1);
    fixture.key_with(Key::End, true, false);
    assert_eq!(fixture.copy(), "bcdef", "End is the end of the visual row");
    let rows = fixture.rows();
    assert_eq!(rows[0].left.caret, 6, "drawn at the end of the upper row");
    assert_eq!(rows[1].left.caret, -1);
    fixture.key_with(Key::End, false, true);
    fixture.key_with(Key::Home, true, true);
    assert_eq!(fixture.copy(), "abcdefgh\nx\nabcdefgh");
}

#[test]
fn page_keys_scroll_the_caret_into_view() {
    let fixture = Fixture::plain(&"line\n".repeat(100), 20);
    fixture.key(Key::PageDown);
    assert_eq!(fixture.viewer.selected_row(), 9);
    assert_eq!(fixture.scroll(), 0.0);
    fixture.key(Key::PageDown);
    assert_eq!(fixture.scroll(), 180.0);
    fixture.key_with(Key::End, false, true);
    assert_eq!(fixture.scroll(), 100.0 * 20.0 - 200.0);
}

#[test]
fn a_new_width_keeps_the_first_visible_line() {
    let text = (0..60)
        .map(|i| format!("{i:02} {}\n", "word ".repeat(10)))
        .collect::<String>();
    let fixture = Fixture::plain(&text, 80);
    fixture.viewer.event(ViewerEvent {
        y: 400.0,
        ..event(ViewerEventKind::Scrolled)
    });
    fixture.resize(74.0 + CELL * 10.0, 200.0);
    let top = (fixture.scroll() / 20.0) as usize;
    assert_eq!(fixture.rows()[top].left.number, "21");
}

#[test]
fn keys_the_viewer_does_not_use_are_left_to_the_window() {
    let fixture = Fixture::plain("a", 10);
    assert!(!fixture.key(Key::Tab));
    assert!(!fixture.key(Key::Escape), "nothing to drop");
    assert!(!fixture.key(Key::F8));
    assert!(!fixture.key_with(Key::Return, false, true));
    fixture.key_with("a", false, true);
    assert!(fixture.key(Key::Escape), "drops the selection");
    assert!(!fixture.key(Key::Escape));
    fixture.key_with("g", false, true);
    assert!(fixture.viewer.view().go_to_line);
    assert!(fixture.key(Key::Escape), "closes go to line");
    assert!(!fixture.viewer.view().go_to_line);
}

fn cell(side: Side, line: u32, mark: Mark) -> Option<Cell> {
    Some(Cell {
        side,
        line,
        mark,
        ..Cell::default()
    })
}

fn pair(left: Option<Cell>, right: Option<Cell>) -> Row {
    Row::Text { left, right }
}

fn context(line: u32, right: u32) -> Row {
    pair(
        cell(Side::Left, line, Mark::Context),
        cell(Side::Right, right, Mark::Context),
    )
}

const LEFT: &str = "one\ntwo\nthree\nold value\nfive\n";
const RIGHT: &str = "one\ntwo\nthree\nnew value\nadded\nfive\n";

fn diff(layout: Layout) -> Content {
    let changed = |side, words: std::ops::Range<u32>| {
        cell(side, 3, Mark::Changed).map(|c| Cell {
            words: vec![words],
            ..c
        })
    };
    let mut rows = vec![
        Entry::Gap(Arc::from([context(0, 0), context(1, 1)])),
        Entry::Row(context(2, 2)),
    ];
    if layout == Layout::Unified {
        rows.push(Entry::Row(pair(changed(Side::Left, 0..3), None)));
        rows.push(Entry::Row(pair(None, changed(Side::Right, 0..3))));
        rows.push(Entry::Row(pair(None, cell(Side::Right, 4, Mark::Added))));
    } else {
        rows.push(Entry::Row(pair(
            changed(Side::Left, 0..3),
            changed(Side::Right, 0..3),
        )));
        rows.push(Entry::Row(pair(None, cell(Side::Right, 4, Mark::Added))));
    }
    rows.push(Entry::Row(context(4, 5)));
    Content {
        documents: [Some(document(LEFT)), Some(document(RIGHT))],
        rows: Arc::new(ListSource::new(layout, rows)),
    }
}

/// 30 columns on each side.
const SIDE_WIDTH: f32 = 2.0 * (74.0 + 30.0 * CELL) + 1.0;

#[test]
fn side_by_side_shows_signs_numbers_fillers_words_and_names() {
    let fixture = Fixture::new(diff(Layout::SideBySide), SIDE_WIDTH);
    let rows = fixture.rows();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].text, "2 unchanged lines");
    let changed = &rows[2];
    assert_eq!(
        (changed.left.sign.as_str(), changed.right.sign.as_str()),
        ("~", "~")
    );
    assert_eq!((changed.left.back, changed.right.back), (1, 2));
    assert_eq!(changed.left.runs.row_data(0).map(|r| r.back), Some(1));
    assert_eq!(changed.right.runs.row_data(0).map(|r| r.back), Some(2));
    assert_eq!(
        changed.label,
        "Changed. Left line 4: old value. Right line 4: new value"
    );
    let added = &rows[3];
    assert_eq!(added.left.back, 3);
    assert_eq!(added.right.sign, "+");
    assert_eq!(added.right.number, "5");
    assert_eq!(added.label, "Added. Right line 5: added");
    assert_eq!(rows[4].label, "Line 5: five");
}

#[test]
fn a_selection_stays_on_one_side_and_arrows_cross_at_the_line_ends() {
    let fixture = Fixture::new(diff(Layout::SideBySide), SIDE_WIDTH);
    let right = 74.0 + 30.0 * CELL + 1.0 + 62.0;
    fixture.pointer(ViewerEventKind::Press, right, 50.0);
    fixture.pointer(ViewerEventKind::Drag, 0.0, 90.0);
    assert_eq!(fixture.copy(), "new value\nadded\n");
    fixture.key_with("a", false, true);
    assert_eq!(fixture.copy(), RIGHT, "gap lines are part of the source");
    // click the start of the right line, then Left goes to the end of the left line
    fixture.pointer(ViewerEventKind::Press, right, 50.0);
    fixture.key(Key::LeftArrow);
    assert_eq!(fixture.rows()[2].left.caret, 9);
    fixture.key(Key::RightArrow);
    assert_eq!(fixture.rows()[2].right.caret, 0);
}

#[test]
fn unified_shows_two_numbers_and_copies_the_lines_as_shown() {
    let fixture = Fixture::new(diff(Layout::Unified), 800.0);
    let rows = fixture.rows();
    assert_eq!(
        (rows[1].left.number.as_str(), rows[1].left.number2.as_str()),
        ("3", "3")
    );
    let signs: Vec<_> = rows[2..5].iter().map(|r| r.left.sign.to_string()).collect();
    assert_eq!(signs, ["−", "+", "+"]);
    assert_eq!(rows[2].label, "Removed. Left line 4: old value");
    assert_eq!(rows[3].label, "Added. Right line 4: new value");
    assert_eq!(text_of(&rows[3].left), "new value");
    fixture.key_with("a", false, true);
    assert_eq!(fixture.copy(), "three\nold value\nnew value\nadded\nfive");
}

#[test]
fn enter_and_click_open_a_gap_and_the_caret_keeps_its_row() {
    let fixture = Fixture::new(diff(Layout::SideBySide), SIDE_WIDTH);
    fixture.key(Key::Return);
    assert_eq!(fixture.rows().len(), 6);
    assert_eq!(fixture.rows()[0].left.number, "1");

    let fixture = Fixture::new(diff(Layout::SideBySide), SIDE_WIDTH);
    fixture.pointer(ViewerEventKind::Press, 5.0, 5.0);
    assert_eq!(fixture.rows().len(), 6);
}

#[test]
fn go_to_line_opens_the_gap_that_hides_it() {
    let fixture = Fixture::new(diff(Layout::SideBySide), SIDE_WIDTH);
    fixture.key_with("g", false, true);
    fixture.viewer.event(ViewerEvent {
        text: "2".into(),
        ..event(ViewerEventKind::GoTo)
    });
    assert!(!fixture.viewer.view().go_to_line);
    assert_eq!(fixture.viewer.selected_row(), 1);
    assert_eq!(fixture.copy(), "two");
}

#[test]
fn a_line_asked_for_before_the_first_geometry_is_shown_even_from_a_gap() {
    let viewer = Viewer::new("Differences");
    viewer.set_content(Some(diff(Layout::SideBySide)));
    viewer.reveal(Side::Left, 1, 0);
    viewer.event(ViewerEvent {
        x: SIDE_WIDTH,
        y: 200.0,
        cell: CELL,
        ..event(ViewerEventKind::Geometry)
    });
    assert_eq!(viewer.view().rows.row_count(), 6);
    assert_eq!(viewer.selected_row(), 1);
}

/// Two nodes under a root that folds them.
struct Tree {
    open: bool,
}

impl RowSource for Tree {
    fn layout(&self) -> Layout {
        Layout::Tree
    }

    fn len(&self) -> usize {
        if self.open { 3 } else { 1 }
    }

    fn row(&self, index: usize) -> Row {
        Row::Node(Node {
            depth: u16::from(index > 0),
            open: (index == 0).then_some(self.open),
            name: ["$", "a", "b"][index].into(),
            value: ["2 items", "1", "2"][index].into(),
            ..Node::default()
        })
    }

    fn toggled(&self, index: usize) -> Option<Arc<dyn RowSource>> {
        (index == 0).then(|| Arc::new(Tree { open: !self.open }) as Arc<dyn RowSource>)
    }
}

#[test]
fn tree_keys_fold_unfold_and_walk() {
    let content = Content {
        documents: [None, None],
        rows: Arc::new(Tree { open: true }),
    };
    let fixture = Fixture::new(content, 600.0);
    let moved = Rc::new(RefCell::new(Vec::new()));
    let sink = moved.clone();
    fixture
        .viewer
        .on_moved(move |row| sink.borrow_mut().push(row));
    fixture.key(Key::RightArrow);
    fixture.key(Key::DownArrow);
    assert_eq!(fixture.viewer.selected_row(), 2);
    assert_eq!(fixture.rows()[2].label, "b: 2. Selected");
    fixture.key(Key::LeftArrow);
    assert_eq!(fixture.viewer.selected_row(), 0, "to the parent");
    fixture.key(Key::LeftArrow);
    assert_eq!(fixture.rows().len(), 1, "folded");
    fixture.key(Key::Return);
    assert_eq!(fixture.rows().len(), 3);
    fixture.key(Key::End);
    assert_eq!(fixture.viewer.selected_row(), 2);
    assert!(
        !fixture.key_with("c", false, true),
        "copy value is the window's"
    );
    assert_eq!(moved.borrow().last(), Some(&2));
}

#[test]
fn half_a_million_rows_end_with_the_note() {
    let fixture = Fixture::plain(&"{}\n".repeat(500_010), 40);
    let rows = fixture.viewer.view().rows;
    assert_eq!(rows.row_count(), 500_001);
    let note = rows.row_data(500_000).expect("note");
    assert_eq!(
        note.text,
        "Showing the first 500,000 rows. Copy and Save still use everything."
    );
    fixture.key_with(Key::End, false, true);
    assert_eq!(fixture.viewer.selected_row(), 499_999);
    assert_eq!(rows.row_data(499_999).expect("row").left.number, "500000");
}

#[test]
fn documents_and_index_jobs_can_go_to_a_worker() {
    fn sendable<T: Send>() {}
    sendable::<Document>();
    sendable::<Content>();
    sendable::<IndexJob>();
    sendable::<Indexed>();
}

#[test]
fn large_content_is_indexed_by_the_owner_and_stale_results_are_dropped() {
    let viewer = Viewer::new("Result");
    let jobs = Rc::new(RefCell::new(Vec::new()));
    let sink = jobs.clone();
    viewer.on_background(move |job| sink.borrow_mut().push(job));
    let geometry = ViewerEvent {
        x: 600.0,
        y: 200.0,
        cell: CELL,
        ..event(ViewerEventKind::Geometry)
    };
    viewer.event(geometry);
    let large = "0123456789\n".repeat(200_000);
    viewer.set_content(Some(Content::plain(document(&large))));
    viewer.set_content(Some(Content::plain(document(&large))));
    let mut jobs = jobs.borrow_mut().drain(..).collect::<Vec<_>>();
    assert_eq!(jobs.len(), 2);
    let (second, first) = (jobs.pop().expect("job"), jobs.pop().expect("job"));
    assert!(
        first
            .cancel_flag()
            .load(std::sync::atomic::Ordering::Relaxed)
    );
    assert!(first.run().is_none(), "cancelled");
    assert_eq!(viewer.view().rows.row_count(), 0, "not indexed yet");
    viewer.install(second.run().expect("indexed"));
    assert_eq!(viewer.view().rows.row_count(), 200_000);
}
