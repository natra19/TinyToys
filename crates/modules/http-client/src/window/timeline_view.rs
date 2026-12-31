//! The Timeline tab: the recorded exchanges as bars on one time axis, and the events.

use std::time::Duration;

use slint::{ComponentHandle, ModelRc, VecModel};

use super::Inner;
use super::state::{RES_TIMELINE, Session};
use crate::jobs::timeline::{Exchange, Span, Timeline};
use crate::response::time_text;
use crate::trust::text;
use crate::ui::{TimelineBar, TimelineData, TimelineEvent, TimelineRow};

fn ended(timeline: &Timeline) -> Duration {
    let exchanges = timeline.exchanges.iter().filter_map(|x| x.end);
    let spans = timeline.exchanges.iter().flat_map(|x| &x.spans);
    let spans = spans.map(|s| s.start + s.took.unwrap_or_default());
    let events = timeline.events.iter().map(|e| e.at);
    exchanges
        .chain(spans)
        .chain(events)
        .max()
        .unwrap_or_default()
}

fn part(time: Duration, whole: Duration) -> f32 {
    if whole.is_zero() {
        0.0
    } else {
        (time.as_secs_f32() / whole.as_secs_f32()).clamp(0.0, 1.0)
    }
}

/// Short parts would all read `0 ms`.
fn span_text(time: Duration) -> String {
    if time > Duration::ZERO && time < Duration::from_millis(1) {
        "< 1 ms".to_owned()
    } else {
        time_text(time)
    }
}

fn bar(span: &Span, exchange: &Exchange, last: bool, whole: Duration) -> TimelineBar {
    let took = span.took.unwrap_or_default();
    TimelineBar {
        name: span.step.name().into(),
        step: span.step as i32,
        start: part(span.start, whole),
        length: part(took, whole),
        time: span_text(took).into(),
        failed: last && exchange.failed == Some(span.step) && !exchange.stopped,
    }
}

fn row(exchange: &Exchange, whole: Duration) -> TimelineRow {
    let failed = exchange.failed.is_some() && !exchange.stopped;
    let status = match exchange.status {
        Some(status) => status.to_string(),
        None if exchange.stopped => "Cancelled".to_owned(),
        None if failed => "Failed".to_owned(),
        None => "…".to_owned(),
    };
    let count = exchange.spans.len();
    let bars: Vec<TimelineBar> = exchange
        .spans
        .iter()
        .enumerate()
        .map(|(at, span)| bar(span, exchange, at + 1 == count, whole))
        .collect();
    let end = exchange.end.unwrap_or(whole);
    TimelineRow {
        label: exchange.label.into(),
        method: text::shown(&exchange.method, 10).into(),
        url: text::shown(&exchange.url, 500).into(),
        status: status.into(),
        total: time_text(end.saturating_sub(exchange.start)).into(),
        reused: exchange.reused,
        failed,
        bars: ModelRc::new(VecModel::from(bars)),
    }
}

impl Inner {
    pub(crate) fn sync_timeline(&self, tab: &Session) {
        let data = self.ui.global::<TimelineData<'_>>();
        data.set_available(tab.trace.is_some());
        let timeline = tab
            .trace
            .as_ref()
            .filter(|_| tab.res_tab == RES_TIMELINE)
            .map(|trace| trace.snapshot())
            .unwrap_or_default();
        let whole = ended(&timeline);
        let rows: Vec<TimelineRow> = timeline.exchanges.iter().map(|x| row(x, whole)).collect();
        let mut events = timeline.events;
        events.sort_by_key(|event| event.at);
        let events: Vec<TimelineEvent> = events
            .iter()
            .map(|event| TimelineEvent {
                time: format!("+{}", time_text(event.at)).into(),
                text: text::shown(&event.text, 600).into(),
                failed: event.failed,
            })
            .collect();
        data.set_total(time_text(whole).into());
        data.set_rows(ModelRc::new(VecModel::from(rows)));
        data.set_events(ModelRc::new(VecModel::from(events)));
    }
}
