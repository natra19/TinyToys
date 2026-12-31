//! At most 255 colours for a set of pixels; the 256th index is left for transparency.
//!
//! Screen content is mostly flat: when the pixels have few colours they are kept exactly.
//! Otherwise colours are counted in bins of 5-6-5 bits, the most frequent ones (backgrounds,
//! text) get their own exact entry and median cut shares the rest.

use std::collections::HashMap;

pub const MAX_COLOURS: usize = 255;
/// Entries reserved at most for frequent colours.
const MAX_PINNED: usize = 96;
/// A colour is frequent when it covers this share of the pixels.
const PINNED_SHARE: u64 = 500;
const BINS: usize = 1 << 16;
const UNKNOWN: u16 = u16::MAX;

pub type Rgb = [u8; 3];

/// A palette and the index of every pixel it was made of.
#[derive(Debug)]
pub struct Indexed {
    pub colours: Vec<Rgb>,
    pub indices: Vec<u8>,
}

/// Indexes `pixels`, which are read twice.
pub fn index(pixels: impl Iterator<Item = Rgb> + Clone) -> Indexed {
    exact(pixels.clone()).unwrap_or_else(|| reduced(pixels))
}

fn exact(pixels: impl Iterator<Item = Rgb>) -> Option<Indexed> {
    let mut colours = Vec::new();
    let mut known: HashMap<Rgb, u8> = HashMap::new();
    let mut last: Option<(Rgb, u8)> = None;
    let mut indices = Vec::with_capacity(pixels.size_hint().0);
    for pixel in pixels {
        let index = match last {
            // Runs of one colour are the common case.
            Some((colour, index)) if colour == pixel => index,
            _ => match known.get(&pixel) {
                Some(&index) => index,
                None if colours.len() < MAX_COLOURS => {
                    let index = colours.len() as u8;
                    colours.push(pixel);
                    known.insert(pixel, index);
                    index
                }
                None => return None,
            },
        };
        last = Some((pixel, index));
        indices.push(index);
    }
    Some(Indexed { colours, indices })
}

/// The pixels of one bin.
#[derive(Clone, Copy, Default)]
struct Bin {
    count: u64,
    sum: [u64; 3],
}

impl Bin {
    fn mean(&self) -> Rgb {
        let half = self.count / 2;
        self.sum.map(|sum| ((sum + half) / self.count.max(1)) as u8)
    }
}

fn bin([r, g, b]: Rgb) -> usize {
    (usize::from(r >> 3) << 11) | (usize::from(g >> 2) << 5) | usize::from(b >> 3)
}

fn reduced(pixels: impl Iterator<Item = Rgb> + Clone) -> Indexed {
    let mut bins = vec![Bin::default(); BINS];
    let mut total = 0;
    for pixel in pixels.clone() {
        let entry = &mut bins[bin(pixel)];
        entry.count += 1;
        for (sum, value) in entry.sum.iter_mut().zip(pixel) {
            *sum += u64::from(value);
        }
        total += 1;
    }
    let colours = choose(&bins, total);
    let mut nearest_of = vec![UNKNOWN; BINS];
    let indices = pixels
        .map(|pixel| {
            let at = bin(pixel);
            if nearest_of[at] == UNKNOWN {
                nearest_of[at] = u16::from(nearest(&colours, bins[at].mean()));
            }
            nearest_of[at] as u8
        })
        .collect();
    Indexed { colours, indices }
}

fn choose(bins: &[Bin], total: u64) -> Vec<Rgb> {
    let mut used: Vec<Bin> = bins.iter().copied().filter(|b| b.count > 0).collect();
    used.sort_unstable_by_key(|b| std::cmp::Reverse(b.count));
    let pinned = used
        .iter()
        .take(MAX_PINNED)
        .take_while(|b| b.count * PINNED_SHARE >= total)
        .count();
    let mut colours: Vec<Rgb> = used[..pinned].iter().map(Bin::mean).collect();
    let rest = used.split_off(pinned);
    colours.extend(median_cut(rest, MAX_COLOURS - pinned));
    colours
}

/// A group of bins, and how much splitting it would gain.
struct Group {
    bins: Vec<Bin>,
    channel: usize,
    score: u64,
}

impl Group {
    fn new(bins: Vec<Bin>) -> Self {
        let (mut low, mut high) = ([u8::MAX; 3], [0u8; 3]);
        let mut count = 0;
        for bin in &bins {
            let mean = bin.mean();
            for c in 0..3 {
                low[c] = low[c].min(mean[c]);
                high[c] = high[c].max(mean[c]);
            }
            count += bin.count;
        }
        // Green counts most to the eye, blue least.
        let range = |c: usize| u64::from(high[c].saturating_sub(low[c])) * [3, 4, 2][c];
        let channel = (0..3).max_by_key(|&c| range(c)).unwrap_or(1);
        let score = if bins.len() < 2 {
            0
        } else {
            // The square root keeps large flat-ish areas from taking every entry.
            count.isqrt() * range(channel) * range(channel)
        };
        Self {
            bins,
            channel,
            score,
        }
    }

    /// Halves by the number of pixels along the widest channel.
    fn split(mut self) -> (Self, Self) {
        let channel = self.channel;
        self.bins.sort_unstable_by_key(|b| b.mean()[channel]);
        let half: u64 = self.bins.iter().map(|b| b.count).sum::<u64>() / 2;
        let mut seen = 0;
        let at = self
            .bins
            .iter()
            .position(|b| {
                seen += b.count;
                seen > half
            })
            .unwrap_or(0)
            .clamp(1, self.bins.len() - 1);
        let upper = self.bins.split_off(at);
        (Self::new(self.bins), Self::new(upper))
    }

    fn mean(&self) -> Rgb {
        let mut all = Bin::default();
        for bin in &self.bins {
            all.count += bin.count;
            for (sum, value) in all.sum.iter_mut().zip(bin.sum) {
                *sum += value;
            }
        }
        all.mean()
    }
}

fn median_cut(bins: Vec<Bin>, most: usize) -> Vec<Rgb> {
    if bins.is_empty() || most == 0 {
        return Vec::new();
    }
    let mut groups = vec![Group::new(bins)];
    while groups.len() < most {
        let widest = (0..groups.len()).max_by_key(|&i| groups[i].score);
        let Some(at) = widest.filter(|&i| groups[i].score > 0) else {
            break;
        };
        let (low, high) = groups.swap_remove(at).split();
        groups.extend([low, high]);
    }
    groups.iter().map(Group::mean).collect()
}

fn nearest(colours: &[Rgb], to: Rgb) -> u8 {
    let distance = |colour: &Rgb| {
        let d = |c: usize| i32::from(colour[c]) - i32::from(to[c]);
        3 * d(0) * d(0) + 4 * d(1) * d(1) + 2 * d(2) * d(2)
    };
    let found = (0..colours.len()).min_by_key(|&i| distance(&colours[i]));
    found.unwrap_or(0) as u8
}
