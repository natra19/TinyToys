//! Rows of the grouped list into lanes. `counts` are the group sizes; rows are numbered in
//! flat order, which is also the order shown: down the first lane, then the second.

/// The extra space before a group that is not first in its lane.
pub(super) fn group_gap(dense: bool) -> f32 {
    if dense { 3.0 } else { 5.0 }
}

/// Whether the row `at` is the first of its group.
pub(super) fn starts_group(counts: &[usize], at: usize) -> bool {
    let mut start = 0;
    for &count in counts {
        if start >= at {
            break;
        }
        start += count;
    }
    start == at
}

/// The height of the rows `start..end` in one lane.
pub(super) fn height(counts: &[usize], start: usize, end: usize, pitch: f32, dense: bool) -> f32 {
    let groups = (start + 1..end)
        .filter(|&at| starts_group(counts, at))
        .count();
    end.saturating_sub(start) as f32 * pitch + groups as f32 * group_gap(dense)
}

/// Where the second lane starts when everything fits in two lanes of `room` height: the
/// group boundary nearest to halfway, not further off than a quarter of the list, the
/// earlier one on a tie; else halfway, through a group.
pub(super) fn fit(counts: &[usize], pitch: f32, dense: bool, room: f32) -> Option<usize> {
    let windows: usize = counts.iter().sum();
    let fits = |split: usize| {
        height(counts, 0, split, pitch, dense) <= room
            && height(counts, split, windows, pitch, dense) <= room
    };
    let off = |split: usize| (2 * split).abs_diff(windows);
    (1..windows)
        .filter(|&at| starts_group(counts, at) && 2 * off(at) <= windows && fits(at))
        .min_by_key(|&at| (off(at), at))
        .or_else(|| {
            [windows / 2, windows.div_ceil(2)]
                .into_iter()
                .find(|&at| fits(at))
        })
}

/// Lanes filled from the row `first` on, each as far as `room` allows and at least one row.
pub(super) fn fill(
    counts: &[usize],
    first: usize,
    lanes: usize,
    pitch: f32,
    dense: bool,
    room: f32,
) -> Vec<(usize, usize)> {
    let windows: usize = counts.iter().sum();
    let mut start = first;
    let mut filled = Vec::with_capacity(lanes);
    while filled.len() < lanes && start < windows {
        let mut end = start + 1;
        while end < windows && height(counts, start, end + 1, pitch, dense) <= room {
            end += 1;
        }
        filled.push((start, end));
        start = end;
    }
    filled
}
