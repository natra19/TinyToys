use std::fs;
use std::time::UNIX_EPOCH;

use tempfile::TempDir;

use super::*;
use crate::{Settings, SettingsStore, SettingsWarning};

fn load(text: &str) -> (Settings, Vec<SettingsWarning>) {
    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    fs::write(store.path(), text).expect("write");
    let loaded = store.load(UNIX_EPOCH).expect("loads");
    (loaded.settings, loaded.warnings)
}

fn invalid(key: &str) -> SettingsWarning {
    SettingsWarning::InvalidValue {
        key: key.to_owned(),
    }
}

#[test]
fn valid_values_are_read() {
    let (settings, warnings) = load(
        "[performance]\nenabled = false\nopen_hotkey = \"\"\nupdate_seconds = 5\n\
         group_by_app = false\nlast_tab = \"performance\"\nwindow_width = 720\n",
    );
    assert_eq!(warnings, []);
    assert_eq!(
        settings.performance,
        Performance {
            enabled: false,
            open_hotkey: None,
            update_seconds: UpdateSeconds::Five,
            group_by_app: false,
            last_tab: PerformanceTab::Performance,
            window_width: 720,
            ..Performance::default()
        }
    );
}

#[test]
fn a_bad_value_costs_only_its_own_key() {
    let (settings, warnings) =
        load("[performance]\nupdate_seconds = 3\nwindow_height = 100\ngroup_by_app = false\n");
    assert!(warnings.contains(&invalid("performance.update_seconds")));
    assert!(warnings.contains(&invalid("performance.window_height")));
    assert_eq!(settings.performance.update_seconds, UpdateSeconds::One);
    assert_eq!(settings.performance.window_height, 640);
    assert!(!settings.performance.group_by_app);
}

#[test]
fn the_stage_two_system_tab_falls_back_to_processes() {
    let (settings, warnings) = load("[performance]\nlast_tab = \"network\"\n");
    assert_eq!(warnings, [invalid("performance.last_tab")]);
    assert_eq!(settings.performance.last_tab, PerformanceTab::Processes);
}

#[test]
fn the_default_hotkey_has_a_different_fallback() {
    let default = Performance::default().open_hotkey;
    assert_ne!(default, Some(Performance::open_hotkey_fallback()));
}

#[test]
fn the_system_tab_can_be_remembered() {
    let (settings, warnings) = load("[performance]\nlast_tab = \"system\"\n");
    assert!(warnings.is_empty());
    assert_eq!(settings.performance.last_tab, PerformanceTab::System);
}

#[test]
fn overlay_values_fall_back_one_by_one_and_opacity_is_clamped() {
    let (settings, warnings) = load(
        "[performance.overlay]\ntoggle_hotkey = \"\"\nlayout = \"tall\"\ncorner = \"bottom-right\"\n\
         monitor = 'DISPLAY\\X'\nopacity = 5\nsize = 3\nshow = \"fullscreen\"\n\
         metrics = [\"fps\", \"ram\", \"later\"]\n",
    );
    assert_eq!(
        warnings.len(),
        2,
        "only the layout and the size: {warnings:?}"
    );
    assert!(warnings.contains(&invalid("performance.overlay.layout")));
    assert!(warnings.contains(&invalid("performance.overlay.size")));
    let expected = Overlay {
        toggle_hotkey: None,
        corner: OverlayCorner::BottomRight,
        monitor: OverlayMonitor::Device("DISPLAY\\X".to_owned()),
        opacity: 70,
        show: OverlayShow::Fullscreen,
        metrics: ["fps", "ram", "later"].map(str::to_owned).to_vec(),
        order: Overlay::legacy_order(),
        ..Overlay::default()
    };
    assert_eq!(settings.performance.overlay, expected);
}

#[test]
fn new_install_overlay_defaults_and_all_new_keys_round_trip() {
    let defaults = Overlay::default();
    assert_eq!(defaults.layout, OverlayLayout::Compact);
    assert_eq!(
        defaults.metrics,
        ["fps", "cpu", "cpu_temp", "gpu", "gpu_temp", "ram"]
    );
    assert_eq!(&defaults.order[..6], &defaults.metrics[..]);
    assert_eq!(defaults.graphs.len(), 14);
    assert_eq!(defaults.background, OverlayBackground::Panel);
    assert_eq!(defaults.accent, OverlayAccent::Metric);
    assert_eq!(defaults.labels, OverlayLabels::Text);
    assert_eq!(defaults.graph_style, OverlayGraphStyle::Line);
    assert_eq!(defaults.history_seconds, OverlayHistorySeconds::Thirty);
    assert_eq!((defaults.offset_x, defaults.offset_y), (0, 0));

    let (settings, warnings) = load(
        "[performance.overlay]\n\
         layout = \"traces\"\n\
         background = \"none\"\n\
         accent = \"load\"\n\
         labels = \"icons\"\n\
         graph_style = \"bars\"\n\
         history_seconds = 60\n\
         corner = \"middle-right\"\n\
         offset_x = -24\n\
         offset_y = 40\n\
         order = [\"ram\", \"future_id\", \"fps\"]\n\
         graphs = [\"fps\", \"future_graph\"]\n",
    );
    assert_eq!(warnings, []);
    let overlay = &settings.performance.overlay;
    assert_eq!(overlay.layout, OverlayLayout::Traces);
    assert_eq!(overlay.background, OverlayBackground::None);
    assert_eq!(overlay.accent, OverlayAccent::Load);
    assert_eq!(overlay.labels, OverlayLabels::Icons);
    assert_eq!(overlay.graph_style, OverlayGraphStyle::Bars);
    assert_eq!(overlay.history_seconds, OverlayHistorySeconds::Sixty);
    assert_eq!(overlay.corner, OverlayCorner::MiddleRight);
    assert_eq!((overlay.offset_x, overlay.offset_y), (-24, 40));
    assert_eq!(overlay.order, ["ram", "future_id", "fps"]);
    assert_eq!(overlay.graphs, ["fps", "future_graph"]);

    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    store.save(&settings).expect("saves");
    let again = store.load(UNIX_EPOCH).expect("loads").settings;
    assert_eq!(again.performance.overlay, *overlay);
}

#[test]
fn old_files_with_compact_and_expanded_and_no_order_use_legacy_order() {
    for (raw, expected) in [
        ("compact", OverlayLayout::Compact),
        ("expanded", OverlayLayout::Expanded),
        ("traces", OverlayLayout::Traces),
        ("solo", OverlayLayout::Solo),
    ] {
        let (settings, warnings) = load(&format!(
            "[performance.overlay]\nlayout = \"{raw}\"\nmetrics = [\"ram\", \"cpu\"]\n"
        ));
        assert_eq!(warnings, [], "{raw}");
        assert_eq!(settings.performance.overlay.layout, expected);
        assert_eq!(settings.performance.overlay.metrics, ["ram", "cpu"]);
        assert_eq!(settings.performance.overlay.order, Overlay::legacy_order());
    }
}

#[test]
fn bad_new_overlay_keys_cost_only_their_own_key_and_empty_graphs_stays_empty() {
    let (settings, warnings) = load(
        "[performance.overlay]\n\
         background = \"glass\"\n\
         accent = \"rainbow\"\n\
         labels = \"both\"\n\
         graph_style = \"area\"\n\
         history_seconds = 45\n\
         corner = \"center\"\n\
         offset_x = \"left\"\n\
         offset_y = 12.5\n\
         order = 9\n\
         graphs = []\n\
         layout = \"solo\"\n",
    );
    for key in [
        "performance.overlay.background",
        "performance.overlay.accent",
        "performance.overlay.labels",
        "performance.overlay.graph_style",
        "performance.overlay.history_seconds",
        "performance.overlay.corner",
        "performance.overlay.offset_x",
        "performance.overlay.offset_y",
        "performance.overlay.order",
    ] {
        assert!(
            warnings.contains(&invalid(key)),
            "missing warning {key}: {warnings:?}"
        );
    }
    assert_eq!(warnings.len(), 9);
    let overlay = &settings.performance.overlay;
    assert_eq!(overlay.layout, OverlayLayout::Solo);
    assert!(
        overlay.graphs.is_empty(),
        "explicit empty graphs stays empty"
    );
    assert_eq!(overlay.background, OverlayBackground::Panel);
    assert_eq!(overlay.accent, OverlayAccent::Metric);
    assert_eq!(overlay.labels, OverlayLabels::Text);
    assert_eq!(overlay.graph_style, OverlayGraphStyle::Line);
    assert_eq!(overlay.history_seconds, OverlayHistorySeconds::Thirty);
    assert_eq!(overlay.corner, OverlayCorner::TopLeft);
    assert_eq!((overlay.offset_x, overlay.offset_y), (0, 0));
    assert_eq!(overlay.order, Overlay::default().order);
}

#[test]
fn all_eight_overlay_corners_and_history_seconds_are_accepted() {
    for (raw, expected) in [
        ("top-left", OverlayCorner::TopLeft),
        ("top-center", OverlayCorner::TopCenter),
        ("top-right", OverlayCorner::TopRight),
        ("middle-left", OverlayCorner::MiddleLeft),
        ("middle-right", OverlayCorner::MiddleRight),
        ("bottom-left", OverlayCorner::BottomLeft),
        ("bottom-center", OverlayCorner::BottomCenter),
        ("bottom-right", OverlayCorner::BottomRight),
    ] {
        let (settings, warnings) = load(&format!("[performance.overlay]\ncorner = \"{raw}\"\n"));
        assert_eq!(warnings, [], "{raw}");
        assert_eq!(settings.performance.overlay.corner, expected);
    }
    for (raw, expected) in [
        (15, OverlayHistorySeconds::Fifteen),
        (30, OverlayHistorySeconds::Thirty),
        (60, OverlayHistorySeconds::Sixty),
    ] {
        let (settings, warnings) =
            load(&format!("[performance.overlay]\nhistory_seconds = {raw}\n"));
        assert_eq!(warnings, [], "{raw}");
        assert_eq!(settings.performance.overlay.history_seconds, expected);
    }
}

#[test]
fn an_overlay_that_is_no_table_is_reported() {
    let (settings, warnings) = load("[performance]\noverlay = 4\nenabled = false\n");
    assert_eq!(warnings, [invalid("performance.overlay")]);
    assert!(!settings.performance.enabled);
    assert_eq!(settings.performance.overlay, Overlay::default());
}

#[test]
fn saving_keeps_unknown_overlay_keys_and_metric_ids() {
    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    fs::write(
        store.path(),
        "[performance.overlay]\nfuture = 1\nmetrics = [\"fps\", \"later\"]\n",
    )
    .expect("write");
    let mut settings = store.load(UNIX_EPOCH).expect("loads").settings;
    settings.performance.overlay.opacity = 90;
    store.save(&settings).expect("saves");
    let text = fs::read_to_string(store.path()).expect("read");
    assert!(text.contains("future = 1") && text.contains("later") && text.contains("opacity = 90"));
    let again = store.load(UNIX_EPOCH).expect("loads").settings;
    assert_eq!(again.performance, settings.performance);
}

#[test]
fn the_fps_flag_is_off_by_default_read_and_kept() {
    let (settings, warnings) = load("[performance]\nenabled = true\n");
    assert!(warnings.is_empty());
    assert!(!settings.performance.fps_added_by_app);

    let (settings, warnings) = load("[performance]\nfps_added_by_app = true\n");
    assert!(warnings.is_empty());
    assert!(settings.performance.fps_added_by_app);

    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    store.save(&settings).expect("saves");
    let again = store.load(UNIX_EPOCH).expect("loads").settings;
    assert!(again.performance.fps_added_by_app);
}

#[test]
fn a_bad_fps_flag_reads_as_not_added() {
    let (settings, warnings) = load("[performance]\nfps_added_by_app = \"yes\"\n");
    assert_eq!(warnings, [invalid("performance.fps_added_by_app")]);
    assert!(!settings.performance.fps_added_by_app);
}

#[test]
fn a_file_without_the_thermal_zone_key_loads_with_it_off() {
    let (settings, warnings) = load("[performance]\ngroup_by_app = false\n");
    assert_eq!(warnings, []);
    assert!(!settings.performance.firmware_thermal_zones);
    let (settings, warnings) = load("[performance]\nfirmware_thermal_zones = true\n");
    assert_eq!(warnings, []);
    assert!(settings.performance.firmware_thermal_zones);
}

#[test]
fn a_file_without_the_vendor_disk_key_loads_with_it_off() {
    let (settings, warnings) = load("[performance]\nfirmware_thermal_zones = true\n");
    assert_eq!(warnings, []);
    assert!(!settings.performance.vendor_disk_queries);
    let (settings, warnings) = load("[performance]\nvendor_disk_queries = true\n");
    assert_eq!(warnings, []);
    assert!(settings.performance.vendor_disk_queries);
}

#[test]
fn the_connections_tab_can_be_remembered() {
    let (settings, warnings) = load("[performance]\nlast_tab = \"connections\"\n");
    assert_eq!(warnings, []);
    assert_eq!(settings.performance.last_tab, PerformanceTab::Connections);
}

#[test]
fn history_is_off_and_kept_seven_days_by_default() {
    let (settings, warnings) = load("[performance]\nenabled = true\n");
    assert_eq!(warnings, []);
    assert!(!settings.performance.record_history);
    assert_eq!(settings.performance.history_days, HistoryDays::Seven);
}

#[test]
fn history_values_are_read_and_saved() {
    for (days, expected) in [
        (1, HistoryDays::One),
        (7, HistoryDays::Seven),
        (30, HistoryDays::Thirty),
    ] {
        let (settings, warnings) = load(&format!(
            "[performance]\nrecord_history = true\nhistory_days = {days}\n"
        ));
        assert_eq!(warnings, []);
        assert!(settings.performance.record_history);
        assert_eq!(settings.performance.history_days, expected);

        let folder = TempDir::new().expect("temp dir");
        let store = SettingsStore::new(folder.path().join("settings.toml"));
        store.save(&settings).expect("saves");
        let again = store.load(UNIX_EPOCH).expect("loads").settings;
        assert_eq!(again.performance, settings.performance);
    }
}

#[test]
fn another_number_of_days_reads_as_seven() {
    let (settings, warnings) = load("[performance]\nhistory_days = 2\nrecord_history = true\n");
    assert_eq!(warnings, [invalid("performance.history_days")]);
    assert_eq!(settings.performance.history_days, HistoryDays::Seven);
    assert!(settings.performance.record_history);
}
