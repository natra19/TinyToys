use tt_core::perf::Unavailable;

use super::*;
use crate::fixtures::id;
use crate::list::RowId;
use crate::rules::Refusal;

fn target<'a>(name: &'a str, pid: u32) -> Target<'a> {
    Target {
        name,
        image: name,
        pid,
    }
}

#[test]
fn values_read_in_their_units() {
    assert_eq!(percent(34.4), "34 %");
    assert_eq!(share(0.25), "0.2 %");
    assert_eq!(bytes(0), "0 KB");
    assert_eq!(bytes(1536), "1.5 KB");
    assert_eq!(bytes(200 * 1024 * 1024), "200 MB");
    assert_eq!(bytes(8_700_000_000), "8.1 GB");
    assert_eq!(bytes_per_second(2048.0), "2 KB/s");
    assert_eq!(bits_per_second(8_000.0), "8 Kbps");
    assert_eq!(bits_per_second(2_500_000_000.0), "2500 Mbps");
    assert_eq!(rpm(3100), "3100 rpm");
    assert_eq!(watts(12.34), "12.3 W");
    assert_eq!(gigahertz(3420), "3.42 GHz");
    assert_eq!(celsius(94.0), "94 °C");
    assert_eq!(uptime(Duration::from_secs(90_061)), "1:01:01:01");
    assert_eq!(
        graph_point(Duration::from_secs(12), &percent(34.0)),
        "12 s ago: 34 %"
    );
    assert_eq!(or_dash(Err::<f32, _>(Unavailable::Failed), percent), "—");
}

#[test]
fn rate_axes_round_in_the_unit_shown() {
    let (top, label) = byte_rate_axis(3.2 * 1024.0 * 1024.0);
    assert_eq!(label, "5 MB/s");
    assert_eq!(top, 5.0 * 1024.0 * 1024.0);
    assert_eq!(
        bit_rate_axis(1_200_000.0),
        (2_000_000.0, "2 Mbps".to_owned())
    );
}

#[test]
fn a_copied_group_row_is_its_total_with_no_pid() {
    let row = Row {
        not_responding: false,
        id: RowId::Process(id(1)),
        kind: RowKind::Group {
            count: 2,
            expanded: false,
        },
        name: "Web\tapp".to_owned(),
        pid: None,
        cpu: Ok(5.0),
        memory: Ok(2048),
        io: Err(Unavailable::NotMeasuredYet),
        gpu: Ok(0.0),
        path: None,
    };
    assert_eq!(
        copy_text(&row),
        "Name\tPID\tCPU\tMemory\tI/O\tGPU\nWeb app (2)\t\t5.0 %\t2 KB\t—\t0.0 %"
    );
}

#[test]
fn end_dialogs_name_the_process_and_warn() {
    let one = end_dialog(&[target("a.exe", 12)]);
    assert_eq!(one.title, "End a.exe?");
    assert_eq!(
        one.body,
        ["a.exe (PID 12)", "Unsaved work in this app will be lost."]
    );
    let group = end_dialog(&[target("a.exe", 1), target("a.exe", 2)]);
    assert_eq!(group.body[0], "a.exe: 2 processes");
}

#[test]
fn a_tree_dialog_names_six_then_counts_the_rest_and_warns_about_explorer() {
    let mut targets = vec![target("Explorer.EXE", 1)];
    targets.extend((2..=9).map(|pid| target("child.exe", pid)));
    let dialog = end_tree_dialog(&targets);
    assert_eq!(
        dialog.body[0],
        "Explorer.EXE (PID 1) and its descendants: 9 processes"
    );
    assert_eq!(dialog.body[7], "and 3 more");
    assert_eq!(
        dialog.body.last().map(String::as_str),
        Some("The taskbar and desktop will close. Windows may restart them.")
    );
}

#[test]
fn the_no_access_dialog_gives_the_reason() {
    let dialog = no_access_dialog("a.exe");
    assert_eq!(dialog.body, [Refusal::NoAccess.reason()]);
}

#[test]
fn used_memory_is_shown_of_the_total() {
    const GIB: u64 = 1 << 30;
    let total = Ok(GIB * 157 / 10);
    assert_eq!(used_of(GIB * 93 / 10, total), "9.3 of 15.7 GB");
    assert_eq!(used_of(GIB / 2, total), "0.5 of 15.7 GB");
    assert_eq!(
        used_of(GIB, Err(tt_core::perf::Unavailable::Failed)),
        "1 GB"
    );
}
