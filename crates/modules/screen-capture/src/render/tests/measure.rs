//! `cargo test --release -p screen-capture measure -- --ignored --nocapture`

use std::time::{Duration, Instant};

use super::*;

fn median(mut run: impl FnMut()) -> Duration {
    let mut times: Vec<Duration> = (0..15)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed()
        })
        .collect();
    times.sort();
    times[times.len() / 2]
}

#[test]
#[ignore = "timing; run in release with --nocapture"]
fn measure_a_4k_capture() {
    let base = filled(3840, 2160, [230, 225, 220, 255]);
    let mut d = document(&base);
    for i in 0..10 {
        let x = 100 + i * 350;
        add(&mut d, Shape::Box(r(x.into(), 100, (x + 300).into(), 300)));
        add(
            &mut d,
            Shape::Arrow {
                from: p(x, 900),
                to: p(x + 250, 500),
            },
        );
        add(&mut d, Shape::Number { at: p(x, 100) });
    }
    let hide = HideStyle::Pixelate { cell: 12 };
    add(
        &mut d,
        Shape::Hide {
            area: r(200, 1200, 1000, 1500),
            style: hide,
        },
    );
    let mut cache = text();
    let full = median(|| {
        export(&base, &d, &mut cache).expect("export");
    });
    let arrow = add(
        &mut d,
        Shape::Arrow {
            from: p(1500, 1500),
            to: p(1800, 1700),
        },
    );
    let mut view = View::default();
    let scene = Scene {
        base: &base,
        document: &d,
        draft: None,
    };
    view.update(scene, d.crop(), &mut cache).expect("first");
    let mut step = 0;
    let shape = d.get(arrow).expect("arrow").shape.clone();
    let mut changed = Rect::default();
    let drag = median(|| {
        step += 1;
        let draft = d
            .draft(Some(arrow), shape.translated(step * 8, 0), Style::default())
            .expect("draft");
        let scene = Scene {
            base: &base,
            document: &d,
            draft: Some(&draft),
        };
        let dirty = view.update(scene, d.crop(), &mut cache).expect("update");
        changed = dirty.expect("changed");
    });
    let long = d
        .add(
            Shape::Arrow {
                from: p(50, 2100),
                to: p(3700, 100),
            },
            Style::default(),
        )
        .expect("arrow");
    let shape = d.get(long).expect("arrow").shape.clone();
    let diagonal = median(|| {
        step += 1;
        let moved = shape.translated(step % 32, 0);
        let draft = d.draft(Some(long), moved, Style::default()).expect("draft");
        let scene = Scene {
            base: &base,
            document: &d,
            draft: Some(&draft),
        };
        view.update(scene, d.crop(), &mut cache).expect("update");
    });
    println!("screen-wide arrow dragged: {diagonal:?}");
    println!(
        "full render 3840x2160, 31 shapes: {full:?}; one dragged arrow: {drag:?} ({}x{})",
        changed.width, changed.height
    );
}

/// The most memory this process has held, in megabytes, as Windows counts it.
fn peak_mb() -> u64 {
    let query = format!(
        "(Get-Process -Id {}).PeakPagedMemorySize64",
        std::process::id()
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &query])
        .output()
        .expect("powershell");
    let bytes: u64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("a number");
    bytes / 1_000_000
}

/// Run alone: the peak is that of the whole process.
#[test]
#[ignore = "memory; run alone in release with --nocapture"]
fn measure_a_banded_export_of_a_long_picture() {
    let base = filled(1920, 30_000, [230, 225, 220, 255]);
    let mut d = document(&base);
    add(&mut d, Shape::Box(r(100, 100, 900, 700)));
    add(
        &mut d,
        Shape::Arrow {
            from: p(100, 29_000),
            to: p(1800, 2000),
        },
    );
    add(&mut d, Shape::Number { at: p(960, 15_000) });
    pixelate(&mut d, r(200, 3000, 1200, 3400));
    add(&mut d, Shape::Highlight(r(0, 10_000, 1920, 10_200)));
    let mut cache = text();
    let run = |d: &Document, cache: &mut TextCache, name: &str| {
        let before = peak_mb();
        let start = Instant::now();
        let mut rows = 0;
        export_bands(&base, d, cache, 1024, |band| rows += band.height()).expect("export");
        let took = start.elapsed();
        assert_eq!(rows, 30_000);
        let base_mb = base.bgra().len() / 1_000_000;
        println!(
            "{name}: base {base_mb} MB, peak before {before} MB, peak after {} MB, {took:?}",
            peak_mb()
        );
    };
    run(&d, &mut cache, "a few shapes");
    pixelate(&mut d, r(0, 0, 1920, 30_000));
    run(&d, &mut cache, "all pixelated");
}
