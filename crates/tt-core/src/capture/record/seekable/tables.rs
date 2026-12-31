//! The new `moov`: the old one with sample tables and durations, without `mvex`.

use super::movie::{Movie, Track};

type Result<T> = std::result::Result<T, &'static str>;

fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Result<Vec<u8>> {
    let size = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let size = u32::try_from(size).map_err(|_| "index too large")?;
    let mut data = Vec::with_capacity(size as usize);
    data.extend(size.to_be_bytes());
    data.extend(name);
    for part in parts {
        data.extend(*part);
    }
    Ok(data)
}

/// A table: version and flags, the number of entries, the entries.
fn table(
    name: &[u8; 4],
    version: u8,
    count: usize,
    entries: impl IntoIterator<Item = u8>,
) -> Result<Vec<u8>> {
    let count = u32::try_from(count).map_err(|_| "index too large")?;
    let mut data = vec![version, 0, 0, 0];
    data.extend(count.to_be_bytes());
    data.extend(entries);
    boxed(name, &[&data])
}

/// `header` with its duration set; `at` is its place in versions 0 and 1.
fn with_duration(header: &[u8], at: (usize, usize), duration: u64) -> Result<Vec<u8>> {
    let mut data = header.to_vec();
    match data.first() {
        Some(0) => {
            let duration = u32::try_from(duration).map_err(|_| "too long for the header")?;
            let field = data.get_mut(at.0..at.0 + 4).ok_or("box too short")?;
            field.copy_from_slice(&duration.to_be_bytes());
        }
        Some(1) => {
            let field = data.get_mut(at.1..at.1 + 8).ok_or("box too short")?;
            field.copy_from_slice(&duration.to_be_bytes());
        }
        _ => return Err("unknown header version"),
    }
    Ok(data)
}

fn sample_tables(track: &Track) -> Result<Vec<u8>> {
    let samples = &track.samples;
    if samples.sizes.is_empty() {
        return Err("a track without samples");
    }
    let mut parts = vec![boxed(b"stsd", &[&track.stsd])?];
    let pairs = samples.durations.iter();
    let pairs = pairs.flat_map(|&(count, value)| [count, value].map(u32::to_be_bytes));
    parts.push(table(b"stts", 0, samples.durations.len(), pairs.flatten())?);
    if samples.compositions.iter().any(|&(_, offset)| offset != 0) {
        let pairs = samples.compositions.iter();
        let pairs = pairs.flat_map(|&(n, offset)| [n.to_be_bytes(), offset.to_be_bytes()]);
        // Version 1 has signed offsets.
        let count = samples.compositions.len();
        parts.push(table(b"ctts", 1, count, pairs.flatten())?);
    }
    // Sound has no `stss`: every sample can be started at.
    if track.video {
        let numbers = samples.sync.iter().flat_map(|n| n.to_be_bytes());
        parts.push(table(b"stss", 0, samples.sync.len(), numbers)?);
    }
    // Which chunks have how many samples: one entry where the number changes.
    let mut groups: Vec<[u32; 3]> = Vec::new();
    for (index, &(_, count)) in samples.chunks.iter().enumerate() {
        if groups.last().is_none_or(|group| group[1] != count) {
            let first = u32::try_from(index + 1).map_err(|_| "index too large")?;
            groups.push([first, count, 1]);
        }
    }
    let entries = groups.iter().flatten().flat_map(|n| n.to_be_bytes());
    parts.push(table(b"stsc", 0, groups.len(), entries)?);
    let count = u32::try_from(samples.sizes.len()).map_err(|_| "index too large")?;
    // Version and flags, no size common to all, the number, then each size.
    let mut sizes = vec![0; 8];
    sizes.extend(count.to_be_bytes());
    sizes.extend(samples.sizes.iter().flat_map(|n| n.to_be_bytes()));
    parts.push(boxed(b"stsz", &[&sizes])?);
    let chunks = samples.chunks.len();
    let large = samples.chunks.iter().any(|&(at, _)| at > u32::MAX.into());
    parts.push(if large {
        let places = samples.chunks.iter().flat_map(|&(at, _)| at.to_be_bytes());
        table(b"co64", 0, chunks, places)?
    } else {
        let places = samples.chunks.iter();
        let places = places.flat_map(|&(at, _)| (at as u32).to_be_bytes());
        table(b"stco", 0, chunks, places)?
    });
    let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
    boxed(b"stbl", &parts)
}

/// A track's duration in the movie's units.
fn in_movie_units(track: &Track, movie: u32) -> Result<u64> {
    let units = u128::from(track.samples.duration) * u128::from(movie);
    let scale = u128::from(track.timescale);
    u64::try_from((units + scale / 2) / scale).map_err(|_| "too long for the header")
}

pub(super) fn moov(movie: &Movie) -> Result<Vec<u8>> {
    let mut longest = 0;
    let mut tracks = Vec::new();
    for track in &movie.tracks {
        let shown = in_movie_units(track, movie.timescale)?;
        longest = longest.max(shown);
        let tkhd = with_duration(&track.tkhd, (20, 28), shown)?;
        let mdhd = with_duration(&track.mdhd, (16, 24), track.samples.duration)?;
        let minf = boxed(
            b"minf",
            &[
                &boxed(&track.header.0, &[&track.header.1])?,
                &boxed(b"dinf", &[&track.dinf])?,
                &sample_tables(track)?,
            ],
        )?;
        let mdia = boxed(
            b"mdia",
            &[
                &boxed(b"mdhd", &[&mdhd])?,
                &boxed(b"hdlr", &[&track.hdlr])?,
                &minf,
            ],
        )?;
        tracks.push(boxed(b"trak", &[&boxed(b"tkhd", &[&tkhd])?, &mdia])?);
    }
    let mvhd = with_duration(&movie.mvhd, (16, 24), longest)?;
    let mvhd = boxed(b"mvhd", &[&mvhd])?;
    let mut parts = vec![mvhd.as_slice()];
    parts.extend(tracks.iter().map(Vec::as_slice));
    boxed(b"moov", &parts)
}
