use std::path::PathBuf;

use super::pixels::to_straight_rgba;
use super::*;

#[test]
fn premultiplied_pixels_are_divided_and_swapped() {
    // BGRA, half transparent: 100 stored for a straight 199
    let mut pixels = vec![100, 50, 0, 128, 10, 20, 30, 255];
    to_straight_rgba(&mut pixels);
    assert_eq!(pixels, [0, 100, 199, 128, 30, 20, 10, 255]);
}

#[test]
fn straight_pixels_are_only_swapped() {
    let mut pixels = vec![200, 50, 0, 128];
    to_straight_rgba(&mut pixels);
    assert_eq!(pixels, [0, 50, 200, 128]);
}

#[test]
fn an_image_without_alpha_becomes_opaque() {
    let mut pixels = vec![1, 2, 3, 0];
    to_straight_rgba(&mut pixels);
    assert_eq!(pixels, [3, 2, 1, 255]);
}

/// An icon that is pending `pending` times, asked with room for `waits` waits.
fn pending_icon(pending: u32, waits: u32) -> (windows::core::Result<u32>, u32) {
    let (mut asked, mut waited) = (0, 0);
    let answer = retry_pending(
        || {
            asked += 1;
            if asked <= pending {
                Err(E_PENDING.into())
            } else {
                Ok(asked)
            }
        },
        || {
            waited += 1;
            waited <= waits
        },
    );
    (answer, asked)
}

#[test]
fn a_pending_icon_is_asked_for_again() {
    let (answer, asked) = pending_icon(3, 10);
    assert_eq!((answer.ok(), asked), (Some(4), 4));
}

#[test]
fn a_pending_icon_is_given_up_when_the_time_is_over() {
    let (answer, asked) = pending_icon(u32::MAX, 2);
    assert_eq!(answer.map_err(|error| error.code()), Err(E_PENDING));
    assert_eq!(asked, 3);
}

#[test]
fn another_failure_is_not_asked_for_again() {
    let mut asked = 0;
    let answer: windows::core::Result<u32> = retry_pending(
        || {
            asked += 1;
            Err(windows::Win32::Foundation::E_FAIL.into())
        },
        || true,
    );
    assert!(answer.is_err());
    assert_eq!(asked, 1);
}

/// Read only, on system files.
#[test]
fn system_icons_have_the_asked_size_and_soft_edges() {
    let system = std::env::var("SystemRoot").expect("SystemRoot");
    let system = PathBuf::from(system);
    let targets = [
        ShellTarget::File(system.join(r"System32\notepad.exe")),
        ShellTarget::Folder(system),
    ];
    for (index, target) in targets.iter().enumerate() {
        for size in [24, 36, 72] {
            let Icon::Image(image) = load_icon(target, size) else {
                panic!("target {index} at {size}: generic");
            };
            assert_eq!((image.width, image.height), (size, size));
            assert_eq!(image.rgba.len(), (size * size * 4) as usize);
            let alphas = image.rgba.iter().skip(3).step_by(4);
            assert!(alphas.clone().any(|&a| a == 0), "no transparent corner");
            assert!(alphas.clone().any(|&a| a > 0 && a < 255), "no soft edge");
        }
    }
}

/// Records what the shell hands out (risk R4). Read only.
#[test]
fn shell_bitmaps_report_their_alpha_kind() {
    let system = PathBuf::from(std::env::var("SystemRoot").expect("SystemRoot"));
    let _apartment = Apartment::enter().expect("apartment");
    for target in [
        ShellTarget::File(system.join(r"System32\notepad.exe")),
        ShellTarget::Folder(system),
    ] {
        let bitmap = bitmap_of(&target, 36).expect("bitmap");
        let (_, _, raw) = pixels::take_bgra(bitmap).expect("pixels");
        let (raw, _) = raw.as_chunks::<4>();
        let soft = raw.iter().filter(|p| p[3] > 0 && p[3] < 255).count();
        let above = raw
            .iter()
            .filter(|p| p[3] < 255 && p[0].max(p[1]).max(p[2]) > p[3])
            .count();
        println!("as stored: soft={soft} colour-above-alpha={above}");
    }
}

#[test]
fn network_and_missing_targets_get_generic_icons() {
    let network = PathBuf::from(r"\\tt-no-such-host\share\a.txt");
    let folder = ShellTarget::Folder(network.clone());
    assert_eq!(load_icon(&folder, 36), Icon::Generic(Generic::Folder));
    let file = ShellTarget::File(network);
    assert_eq!(load_icon(&file, 36), Icon::Generic(Generic::Document));
    let app = ShellTarget::App("TinyToys.Test.NoSuchApp!App".to_owned());
    assert_eq!(load_icon(&app, 36), Icon::Generic(Generic::App));
}

/// Reads this PC's own apps, in a process that knows the scale like the app does: Windows
/// draws small icons differently for a program that does not. Run it alone; shows nothing.
#[test]
#[ignore = "reads the apps of this PC"]
fn no_app_icon_is_left_small_in_a_frame() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext,
    };
    // SAFETY: plain calls, before this process makes any window.
    let dpi = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .expect("scale awareness");
        GetDpiForSystem()
    };
    let apps = super::super::installed_apps().expect("apps");
    let mut small = Vec::new();
    for app in &apps {
        let Icon::Image(icon) = load_icon(&ShellTarget::App(app.app_id.clone()), 100) else {
            continue;
        };
        let solid = icon.rgba.as_chunks::<4>().0.iter().zip(0_u32..);
        let (mut low, mut high) = ((100, 100), (0, 0));
        for (_, at) in solid.filter(|(pixel, _)| pixel[3] >= 128) {
            let (x, y) = (at % 100, at / 100);
            low = (low.0.min(x), low.1.min(y));
            high = (high.0.max(x + 1), high.1.max(y + 1));
        }
        let side = high
            .0
            .saturating_sub(low.0)
            .max(high.1.saturating_sub(low.1));
        if side < 50 {
            small.push((&app.name, side));
        }
    }
    println!("{} apps at {dpi} dpi, too small: {small:?}", apps.len());
    assert!(small.is_empty());
}
