use super::*;
use crate::overlay::metrics::Value;

fn scalar(metric: Metric, value: f32) -> (Metric, State) {
    (
        metric,
        State::Value(Value {
            label: metric.label(),
            text: format!("{value:.0}"),
            plot: Some(SampleValue::Scalar {
                value,
                ceiling: metric.default_ceiling(),
                slow: false,
            }),
            load_high: false,
            four_digit: false,
        }),
    )
}

#[test]
fn window_right_aligns_and_keeps_missing_gaps_without_interpolation() {
    let mut history = History::default();
    history.push(&[scalar(Metric::Cpu, 20.0)]);
    history.push(&[(Metric::Cpu, State::Missing("CPU"))]);
    history.push(&[scalar(Metric::Cpu, 50.0)]);

    let (win15, ceiling) = history.window(Metric::Cpu, 15);
    assert_eq!(win15.len(), 15);
    assert_eq!(ceiling, 100.0);
    assert!(
        win15[..12]
            .iter()
            .all(|p| matches!(p, SamplePoint::Missing))
    );
    assert_eq!(
        win15[12],
        SamplePoint::Scalar {
            value: 20.0,
            slow: false
        }
    );
    assert_eq!(win15[13], SamplePoint::Missing);
    assert_eq!(
        win15[14],
        SamplePoint::Scalar {
            value: 50.0,
            slow: false
        }
    );
}

#[test]
fn history_caps_at_60_samples_and_slices_for_15_30_60() {
    let mut history = History::default();
    for i in 1..=75 {
        history.push(&[scalar(Metric::Fps, i as f32)]);
    }
    let (win60, _) = history.window(Metric::Fps, 60);
    let (win30, _) = history.window(Metric::Fps, 30);
    let (win15, _) = history.window(Metric::Fps, 15);
    assert_eq!((win60.len(), win30.len(), win15.len()), (60, 30, 15));
    assert_eq!(
        win60[0],
        SamplePoint::Scalar {
            value: 16.0,
            slow: false
        }
    );
    assert_eq!(
        win30[0],
        SamplePoint::Scalar {
            value: 46.0,
            slow: false
        }
    );
    assert_eq!(
        win15[0],
        SamplePoint::Scalar {
            value: 61.0,
            slow: false
        }
    );
    assert_eq!(
        win15[14],
        SamplePoint::Scalar {
            value: 75.0,
            slow: false
        }
    );
}

#[test]
fn clear_resets_history_on_hide_and_clear_fps_resets_only_fps() {
    let mut history = History::default();
    history.push(&[scalar(Metric::Fps, 120.0), scalar(Metric::Cpu, 40.0)]);
    history.clear_fps();
    assert!(
        history
            .window(Metric::Fps, 15)
            .0
            .iter()
            .all(|p| matches!(p, SamplePoint::Missing))
    );
    assert_eq!(
        history.window(Metric::Cpu, 15).0[14],
        SamplePoint::Scalar {
            value: 40.0,
            slow: false
        }
    );
    history.clear();
    assert!(
        history
            .window(Metric::Cpu, 15)
            .0
            .iter()
            .all(|p| matches!(p, SamplePoint::Missing))
    );
}
