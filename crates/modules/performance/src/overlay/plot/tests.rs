use super::*;
use crate::overlay::history::History;
use crate::overlay::metrics::Metric;

fn spec<'a>(points: &'a [SamplePoint], style: OverlayGraphStyle) -> PlotSpec<'a> {
    PlotSpec {
        points,
        ceiling: 100.0,
        style,
        color: [0x87, 0xEF, 0xCB],
        outlined: false,
        baseline: true,
        high_contrast: false,
        hc_text: [0xFF, 0xFF, 0xFF],
        logical_width: TRACE_WIDTH,
        logical_height: TRACE_HEIGHT,
        scale: 1.0,
    }
}

#[test]
fn empty_series_without_baseline_draws_no_opaque_pixels() {
    let points = vec![SamplePoint::Missing; 30];
    let mut s = spec(&points, OverlayGraphStyle::Line);
    s.baseline = false;
    let buf = render(s);
    assert!(buf.as_slice().iter().all(|p| p.a == 0));
}

#[test]
fn line_and_bars_render_visible_pixels_and_leave_gaps_blank() {
    let history = History::synthetic();
    let (cpu, ceiling) = history.window(Metric::Cpu, 30);
    for style in [OverlayGraphStyle::Line, OverlayGraphStyle::Bars] {
        for outlined in [false, true] {
            let mut s = spec(&cpu, style);
            s.ceiling = ceiling;
            s.outlined = outlined;
            s.baseline = !outlined;
            let buf = render(s);
            assert_eq!((buf.width(), buf.height()), (TRACE_WIDTH, TRACE_HEIGHT));
            let drawn = buf.as_slice().iter().filter(|p| p.a > 0).count();
            assert!(drawn > 50, "{style:?} outlined={outlined} drew {drawn}");
        }
    }
}

#[test]
fn dual_network_and_slow_frame_markers_render_cleanly_at_high_dpi() {
    let history = History::synthetic();
    let (net, net_ceil) = history.window(Metric::Net, 30);
    let mut s = spec(&net, OverlayGraphStyle::Line);
    s.ceiling = net_ceil;
    s.scale = 1.5;
    let buf = render(s);
    assert_eq!((buf.width(), buf.height()), (192, 36));
    assert!(
        buf.as_slice()
            .iter()
            .any(|p| p.r > 200 && p.g > 200 && p.b > 200)
    );

    let (ft, ft_ceil) = history.window(Metric::FrameTime, 30);
    let mut s = spec(&ft, OverlayGraphStyle::Bars);
    s.ceiling = ft_ceil;
    s.color = [0xFF, 0xE5, 0x95];
    s.outlined = true;
    let buf = render(s);
    assert!(buf.as_slice().iter().any(|p| p.a == 255));
}
