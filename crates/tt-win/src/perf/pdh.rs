//! A PDH query over English counter names.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::PCWSTR;

use crate::handle::wide;

/// Without it percent counters are cut at 100, and turbo clocks read as the base clock.
const PDH_FMT_NOCAP100: u32 = 0x8000;
/// Two readers in the same tick share one collect: a rate over microseconds is noise.
const REUSE: Duration = Duration::from_millis(500);

/// Instance name to value; `None` where PDH marks the item invalid.
pub(super) type Items = Vec<(String, Option<f64>)>;

pub(super) struct Query {
    handle: PDH_HQUERY,
    counters: Vec<PDH_HCOUNTER>,
    data: HashMap<usize, Items>,
    collects: u32,
    at: Option<Instant>,
}

impl Query {
    /// `paths` are English wildcard or instance paths; counters are addressed by index.
    pub(super) fn open(paths: &[&str]) -> Result<Self, u32> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null data source means live data; `handle` is a valid out pointer.
        let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) };
        if status != 0 {
            return Err(status);
        }
        let mut query = Self {
            handle,
            counters: Vec::with_capacity(paths.len()),
            data: HashMap::new(),
            collects: 0,
            at: None,
        };
        for path in paths {
            let path = wide(path);
            let mut counter = PDH_HCOUNTER::default();
            // SAFETY: an open query and a NUL-terminated path.
            let status = unsafe {
                PdhAddEnglishCounterW(query.handle, PCWSTR(path.as_ptr()), 0, &mut counter)
            };
            if status != 0 {
                return Err(status);
            }
            query.counters.push(counter);
        }
        Ok(query)
    }

    /// Takes a new sample unless one was just taken.
    pub(super) fn collect(&mut self) {
        if self.at.is_some_and(|at| at.elapsed() < REUSE) {
            return;
        }
        // SAFETY: an open query.
        let status = unsafe { PdhCollectQueryData(self.handle) };
        self.data.clear();
        self.at = Some(Instant::now());
        if status != 0 {
            tracing::debug!(code = format_args!("{status:#010x}"), "no counter data");
            return;
        }
        self.collects = self.collects.saturating_add(1);
        for (index, &counter) in self.counters.iter().enumerate() {
            if let Some(items) = formatted(counter) {
                self.data.insert(index, items);
            }
        }
    }

    /// All instances of a counter in the last sample, or why there is no valid one.
    pub(super) fn items(&self, index: usize) -> Reading<&Items> {
        match self.data.get(&index) {
            Some(items) if items.iter().any(|(_, value)| value.is_some()) => Ok(items),
            // Rate counters have a value from the second sample on.
            _ if self.collects < 2 => Err(Unavailable::NotMeasuredYet),
            _ => Err(Unavailable::NotReported),
        }
    }

    /// All instances of the last sample, also before any of them has a value.
    pub(super) fn names(&self, index: usize) -> Option<&Items> {
        self.data.get(&index)
    }

    /// The value of one instance.
    pub(super) fn value(&self, index: usize, instance: &str) -> Reading<f64> {
        self.items(index)?
            .iter()
            .find(|(name, _)| name == instance)
            .and_then(|&(_, value)| value)
            .ok_or(Unavailable::NotReported)
    }
}

fn formatted(counter: PDH_HCOUNTER) -> Option<Items> {
    let format = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100);
    let (mut size, mut count) = (0u32, 0u32);
    // SAFETY: a size query; no buffer is passed.
    let status =
        unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None) };
    if status != PDH_MORE_DATA {
        return None;
    }
    // `u64` elements give the item structs their alignment.
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let first = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    // SAFETY: the buffer holds at least `size` bytes.
    let status = unsafe {
        PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(first))
    };
    if status != 0 {
        return None;
    }
    // SAFETY: PDH wrote `count` items at the start of the buffer, which outlives the slice.
    let items = unsafe { std::slice::from_raw_parts(first, count as usize) };
    let read = |item: &PDH_FMT_COUNTERVALUE_ITEM_W| {
        // SAFETY: the name is NUL-terminated inside the buffer.
        let name = unsafe { item.szName.to_string() }.unwrap_or_default();
        let status = item.FmtValue.CStatus;
        let valid = status == PDH_CSTATUS_VALID_DATA || status == PDH_CSTATUS_NEW_DATA;
        // SAFETY: the value was asked for as a double.
        let value = unsafe { item.FmtValue.Anonymous.doubleValue };
        (name, valid.then_some(value).filter(|v| v.is_finite()))
    };
    Some(items.iter().map(read).collect())
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: the query is owned by this value. Nothing to do on failure.
        let _ = unsafe { PdhCloseQuery(self.handle) };
    }
}
