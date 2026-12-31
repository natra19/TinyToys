//! Every state of the Compare tab, rendered. `TT_SHOTS=<folder>` writes `compare-*.png`.

use slint::{ComponentHandle, PhysicalSize, Rgb8Pixel};

use super::{Screen, TimerKind};
use crate::ui::CompareData;

const OLD_JSON: &str = r#"{"name":"tinytoys","tools":["awake","notes"],"version":1.0,"owner":"Lan","a":1,"b":2,"c":3}"#;
const NEW_JSON: &str = "{ // new\n\"version\": 1, \"name\": \"tinytoys\", \"tools\": [\"awake\", \"notes\"],\n\"owner\": \"Lan\", \"a\": 1, \"b\": 2, \"c\": 3, \"c\": 3 }";

fn config(port: &str, greeting: &str, level: &str, last: &str) -> String {
    let options: String = (0..40)
        .map(|i| format!("option_{i} = value {i}\n"))
        .collect();
    format!(
        "[server]\nhost = example.local\nport = {port}\ntimeout = 30\n{options}greeting = Xin chào \
         {greeting} 😀\nretries = 3\n[log]\nlevel = {level}\n{last}\n"
    )
}

impl Screen {
    /// The next change while its frame is up: one frame only, so that 600 ms do not pass.
    fn framed(&self, name: &str) {
        self.screen.set_size(PhysicalSize::new(1000, 680));
        self.settle();
        self.setup.ui().global::<CompareData<'_>>().invoke_step(1);
        let mut buffer = vec![Rgb8Pixel::default(); 1000 * 680];
        for _ in 0..2 {
            self.frame(&mut buffer, 1000);
        }
        self.save(&format!("{}-{name}", self.prefix), &buffer, 1000, 680);
    }

    fn compare(&self, work: impl FnOnce(&CompareData<'_>)) {
        work(&self.setup.ui().global::<CompareData<'_>>());
        self.settle();
    }

    fn sides(&self, left: &str, right: &str) {
        self.compare(|d| {
            d.invoke_clear(0);
            d.invoke_clear(1);
            d.set_left_text(left.into());
            d.invoke_edited(0);
            d.set_right_text(right.into());
            d.invoke_edited(1);
        });
    }
}

fn opened(dark: bool) -> Screen {
    let mut screen = Screen::new(dark);
    screen.prefix = "compare";
    screen.setup.ui().invoke_tab_requested(1);
    screen.settle();
    screen
}

fn old() -> String {
    config("8080", "thế giới", "info", "# old comment")
}

fn new() -> String {
    config(
        "9090",
        "Việt Nam",
        "INFO",
        "path = C:\\logs\\app\nextra = 1",
    )
}

fn text_states(dark: bool) {
    let screen = opened(dark);
    screen.both("empty");
    screen.sides(&old(), &new());
    screen.both("inputs");
    screen.compare(|d| d.invoke_compare());
    screen.both("side");
    screen.draw("side-150", 1000, 680, 1.5);
    screen.draw("side-200", 1000, 680, 2.0);
    screen.draw("side-min-150", 720, 480, 1.5);
    screen.draw("side-min-200", 720, 480, 2.0);
    screen.draw("side", 1000, 680, 1.0);
    screen.compare(|d| d.invoke_step(1));
    screen.both("next-change");
    screen.framed("framed");
    screen.press("cf-options");
    screen.draw("options", 1000, 680, 1.0);
    screen.compare(|d| d.invoke_ignore_case_requested(true));
    screen.draw("options-marked", 1000, 680, 1.0);
    screen.draw("options-min", 720, 480, 1.0);
    screen.compare(|d| {
        d.set_menu_open(false);
        d.invoke_ignore_case_requested(false);
    });
    screen.compare(|d| d.invoke_view_requested(1));
    screen.both("unified");
    screen.compare(|d| d.invoke_view_requested(0));
    screen.sides(&old(), &old());
    screen.compare(|d| d.invoke_compare());
    screen.both("identical");
    screen.sides("A  b\n", "a b\n");
    screen.compare(|d| {
        d.invoke_ignore_case_requested(true);
        d.invoke_whitespace_requested(2);
        d.invoke_compare();
    });
    screen.both("no-differences");
    let long = format!("{} end", "a long line that wraps ".repeat(12));
    screen.compare(|d| {
        d.invoke_ignore_case_requested(false);
        d.invoke_whitespace_requested(0);
    });
    screen.sides(&format!("x\n{long}\ny\n"), "x\nshort\ny\n漢字 added\n");
    screen.compare(|d| d.invoke_compare());
    screen.both("wrapped");
}

fn json_states(dark: bool) {
    let screen = opened(dark);
    screen.sides(OLD_JSON, NEW_JSON);
    screen.compare(|d| {
        d.invoke_as_json_requested(true);
        d.invoke_compare();
    });
    screen.both("json");
    screen.sides(OLD_JSON, "{\n  \"a\": 1,\n  oops\n}");
    screen.compare(|d| d.invoke_compare());
    screen.both("json-error");
    screen.sides("<a><b id=\"1\"/></a>", "<a><b id=\"2\"/></a>");
    screen.compare(|d| {
        d.invoke_as_json_requested(false);
        d.invoke_compare();
    });
    screen.both("xml");
}

fn work_states(dark: bool) {
    let screen = opened(dark);
    screen.sides(&old(), &new());
    screen.compare(|d| d.invoke_compare());
    // the job is left waiting: the old result dimmed, Working and Cancel
    screen
        .setup
        .ui()
        .global::<CompareData<'_>>()
        .invoke_ignore_case_requested(true);
    screen.setup.desktop.fire(TimerKind::Working);
    let mut buffer = vec![Rgb8Pixel::default(); 1000 * 680];
    screen.screen.set_size(PhysicalSize::new(1000, 680));
    for _ in 0..3 {
        screen.frame(&mut buffer, 1000);
    }
    screen.save("compare-working", &buffer, 1000, 680);
    screen.compare(|d| d.invoke_cancel());
    screen.both("cancelled");
    screen.compare(|d| d.invoke_clear(0));
    let large: String = (0..15_000)
        .map(|i| format!("row {i} of the file\n"))
        .collect();
    screen.compare(|d| d.invoke_paste(0));
    let token = screen.setup.desktop.reads.borrow_mut().remove(0);
    screen.setup.reply(crate::window::Reply::Clipboard {
        token,
        clip: crate::window::Clip::Text(large),
    });
    screen.settle();
    screen.both("large");
}

#[test]
fn compare_high_contrast() {
    let mut screen = opened(true);
    screen.high_contrast();
    screen.both("empty");
    screen.sides(&old(), &new());
    screen.both("inputs");
    screen.compare(|d| d.invoke_compare());
    screen.both("side");
    screen.press("cf-options");
    screen.draw("options", 1000, 680, 1.0);
}

#[test]
fn compare_light() {
    text_states(false);
}

#[test]
fn compare_dark() {
    text_states(true);
}

#[test]
fn compare_json_light() {
    json_states(false);
}

#[test]
fn compare_json_dark() {
    json_states(true);
}

#[test]
fn compare_work_light() {
    work_states(false);
}

#[test]
fn compare_work_dark() {
    work_states(true);
}
