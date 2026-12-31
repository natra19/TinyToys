//! What a fragmented MP4 says about its video track, the first one: enough to know how long the
//! file sink made the samples. Both functions take the content of a box, without its header.

/// The boxes directly inside `data` with the given name.
fn inside<'a>(data: &'a [u8], name: &'a [u8; 4]) -> impl Iterator<Item = &'a [u8]> {
    let mut rest = data;
    std::iter::from_fn(move || {
        loop {
            let size = word(rest, 0)? as usize;
            let found = rest.get(4..8)?;
            let body = rest.get(8..size)?;
            rest = &rest[size..];
            if found == name {
                return Some(body);
            }
        }
    })
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at + 4)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Units a second of the first track, from a `moov`.
pub fn video_timescale(moov: &[u8]) -> Option<u32> {
    let trak = inside(moov, b"trak").next()?;
    let mdia = inside(trak, b"mdia").next()?;
    let mdhd = inside(mdia, b"mdhd").next()?;
    // Version 1 has 64-bit times before the scale.
    let at = if mdhd.first() == Some(&1) { 20 } else { 12 };
    word(mdhd, at).filter(|&scale| scale > 0)
}

/// Samples of track 1 in a `moof`, and their summed length; `None` when it has none or does not
/// give a length for each.
pub fn video_run(moof: &[u8]) -> Option<(usize, u64)> {
    let (mut count, mut length) = (0, 0u64);
    for traf in inside(moof, b"traf") {
        let header = inside(traf, b"tfhd").next()?;
        if word(header, 4) != Some(1) {
            continue;
        }
        for run in inside(traf, b"trun") {
            let flags = word(run, 0)? & 0x00FF_FFFF;
            if flags & 0x100 == 0 {
                return None;
            }
            let samples = word(run, 4)? as usize;
            let mut at = 8
                + 4 * (flags & 0x1).count_ones() as usize
                + 4 * (flags & 0x4).count_ones() as usize;
            let each = 4 * (flags & 0xF00).count_ones() as usize;
            for _ in 0..samples {
                length += u64::from(word(run, at)?);
                at += each;
            }
            count += samples;
        }
    }
    (count > 0).then_some((count, length))
}
