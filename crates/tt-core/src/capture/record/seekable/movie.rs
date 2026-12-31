//! What the `moov` says about the tracks and the `moof` boxes about their samples.

use std::ops::Range;

/// A track may have a day of pictures at 60 a second.
const MAX_SAMPLES: usize = 6_000_000;
/// NAL units looked at before a sample counts as strange.
const MAX_UNITS: u32 = 64;

type Result<T> = std::result::Result<T, &'static str>;

pub(super) fn word(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at.saturating_add(4)).ok_or("box too short")?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn long(data: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from(word(data, at)?) << 32 | u64::from(word(data, at.saturating_add(4))?))
}

/// The boxes of `data`, which holds nothing else: name and content.
fn children(mut data: &[u8]) -> Result<Vec<([u8; 4], &[u8])>> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let size = word(data, 0)? as usize;
        let body = data.get(8..size).ok_or("bad box inside")?;
        found.push(([data[4], data[5], data[6], data[7]], body));
        data = &data[size..];
    }
    Ok(found)
}

pub(super) fn has(data: &[u8], name: &[u8; 4]) -> bool {
    children(data).is_ok_and(|found| found.iter().any(|(found, _)| found == name))
}

/// Exactly the boxes named, each once, in any order.
fn exactly<'a, const N: usize>(data: &'a [u8], names: [&[u8; 4]; N]) -> Result<[&'a [u8]; N]> {
    let mut found = [None; N];
    for (name, body) in children(data)? {
        let at = names.iter().position(|&n| *n == name);
        let at = at.ok_or("unknown box inside")?;
        if found[at].replace(body).is_some() {
            return Err("box twice");
        }
    }
    if found.iter().any(Option::is_none) {
        return Err("box missing");
    }
    Ok(found.map(Option::unwrap_or_default))
}

/// Samples of one track that lie one after the other.
pub(super) struct Run {
    track: usize,
    offset: u64,
    samples: Vec<Sample>,
}

struct Sample {
    size: u32,
    duration: u32,
    composition: i32,
    sync: bool,
}

/// Values with the number of samples in a row that have them.
pub(super) type Repeated<T> = Vec<(u32, T)>;

fn repeat<T: PartialEq>(list: &mut Repeated<T>, value: T) {
    match list.last_mut() {
        Some((count, last)) if *last == value => *count += 1,
        _ => list.push((1, value)),
    }
}

#[derive(Default)]
pub(super) struct Samples {
    pub(super) sizes: Vec<u32>,
    pub(super) durations: Repeated<u32>,
    pub(super) compositions: Repeated<i32>,
    /// Numbers, from 1, of the samples decoding can start at. Video only.
    pub(super) sync: Vec<u32>,
    /// Place and sample count of each run.
    pub(super) chunks: Vec<(u64, u32)>,
    /// In the track's units.
    pub(super) duration: u64,
}

pub(super) struct Track {
    id: u32,
    pub(super) video: bool,
    pub(super) timescale: u32,
    pub(super) tkhd: Vec<u8>,
    pub(super) mdhd: Vec<u8>,
    pub(super) hdlr: Vec<u8>,
    /// `vmhd` or `smhd`, with its name.
    pub(super) header: ([u8; 4], Vec<u8>),
    pub(super) dinf: Vec<u8>,
    pub(super) stsd: Vec<u8>,
    pub(super) samples: Samples,
}

pub(super) struct Movie {
    pub(super) mvhd: Vec<u8>,
    pub(super) timescale: u32,
    pub(super) tracks: Vec<Track>,
}

/// Where the time scale is in `mvhd` and `mdhd`: after times of 32 or, in version 1, 64 bits.
fn timescale(header: &[u8]) -> Result<u32> {
    let at = match header.first() {
        Some(0) => 12,
        Some(1) => 20,
        _ => return Err("unknown header version"),
    };
    let scale = word(header, at)?;
    if scale == 0 {
        return Err("no time scale");
    }
    Ok(scale)
}

/// A table of the old `moov`: it must have no entry.
fn empty(table: &[u8]) -> Result<()> {
    if table.iter().any(|&byte| byte != 0) {
        return Err("sample table in the old moov");
    }
    Ok(())
}

fn track(data: &[u8]) -> Result<Track> {
    let [tkhd, mdia] = exactly(data, [b"tkhd", b"mdia"])?;
    let [mdhd, hdlr, minf] = exactly(mdia, [b"mdhd", b"hdlr", b"minf"])?;
    let kind = hdlr.get(8..12).ok_or("box too short")?;
    let video = match kind {
        b"vide" => true,
        b"soun" => false,
        _ => return Err("unknown kind of track"),
    };
    let name = if video { *b"vmhd" } else { *b"smhd" };
    let [header, dinf, stbl] = exactly(minf, [&name, b"dinf", b"stbl"])?;
    let [stsd, stts, stsc, stsz, stco, stss] =
        exactly(stbl, [b"stsd", b"stts", b"stsc", b"stsz", b"stco", b"stss"])?;
    for table in [stts, stsc, stsz, stco, stss] {
        empty(table)?;
    }
    if word(stsd, 4)? != 1 {
        return Err("more than one sample description");
    }
    if video {
        // The NAL units are looked into: H.264 with 4-byte lengths.
        let entry = children(stsd.get(8..).ok_or("box too short")?)?;
        let [(entry_name, entry)] = entry[..] else {
            return Err("more than one sample description");
        };
        let inner = children(entry.get(78..).ok_or("box too short")?)?;
        let avcc = inner.iter().find(|(name, _)| name == b"avcC");
        let lengths = avcc.and_then(|(_, avcc)| avcc.get(4));
        if entry_name != *b"avc1" || lengths.is_none_or(|byte| byte & 3 != 3) {
            return Err("not the H.264 we write");
        }
    }
    let id_at = if tkhd.first() == Some(&1) { 20 } else { 12 };
    Ok(Track {
        id: word(tkhd, id_at)?,
        video,
        timescale: timescale(mdhd)?,
        tkhd: tkhd.to_vec(),
        mdhd: mdhd.to_vec(),
        hdlr: hdlr.to_vec(),
        header: (name, header.to_vec()),
        dinf: dinf.to_vec(),
        stsd: stsd.to_vec(),
        samples: Samples::default(),
    })
}

impl Movie {
    pub(super) fn parse(moov: &[u8]) -> Result<Self> {
        let (mut mvhd, mut tracks, mut fragmented) = (None, Vec::<Track>::new(), false);
        for (name, body) in children(moov)? {
            match &name {
                b"mvhd" if mvhd.is_none() => mvhd = Some(body),
                b"trak" if tracks.len() < 2 => {
                    let found = track(body)?;
                    if tracks.iter().any(|t| t.id == found.id) {
                        return Err("track twice");
                    }
                    tracks.push(found);
                }
                b"mvex" => fragmented = true,
                _ => return Err("unknown box inside"),
            }
        }
        let mvhd = mvhd.ok_or("box missing")?;
        if !fragmented || tracks.iter().filter(|t| t.video).count() != 1 {
            return Err("not one of our recordings");
        }
        Ok(Self {
            mvhd: mvhd.to_vec(),
            timescale: timescale(mvhd)?,
            tracks,
        })
    }

    /// The runs of the `number`th `moof`.
    pub(super) fn fragment(&self, moof: &[u8], number: u32) -> Result<Vec<Run>> {
        let mut runs = Vec::new();
        let mut numbered = false;
        for (name, body) in children(moof)? {
            match &name {
                b"mfhd" => numbered = word(body, 4)? == number,
                b"traf" => self.track_fragment(body, &mut runs)?,
                _ => return Err("unknown box inside"),
            }
        }
        if !numbered {
            return Err("fragment missing");
        }
        Ok(runs)
    }

    fn track_fragment(&self, traf: &[u8], runs: &mut Vec<Run>) -> Result<()> {
        let mut inside = children(traf)?.into_iter();
        let (name, tfhd) = inside.next().ok_or("box missing")?;
        // Only the base offset follows the track; the sink adds four zero bytes.
        if name != *b"tfhd" || word(tfhd, 0)? != 1 || tfhd.len() > 20 {
            return Err("unknown track fragment header");
        }
        if tfhd
            .get(16..)
            .is_some_and(|rest| rest.iter().any(|&b| b != 0))
        {
            return Err("unknown track fragment header");
        }
        let id = word(tfhd, 4)?;
        let track = self.tracks.iter().position(|t| t.id == id);
        let track = track.ok_or("unknown track")?;
        let base = long(tfhd, 8)?;
        for (name, trun) in inside {
            if name != *b"trun" {
                return Err("unknown box inside");
            }
            let first = word(trun, 0)?;
            let (version, flags) = (first >> 24, first & 0x00FF_FFFF);
            // Data offset, and for each sample duration, size, flags and maybe composition.
            if version > 1 || !matches!(flags, 0x701 | 0xF01) {
                return Err("unknown run");
            }
            let count = word(trun, 4)? as usize;
            let each = if flags == 0xF01 { 16 } else { 12 };
            if count.checked_mul(each) != trun.len().checked_sub(12) {
                return Err("run of another length");
            }
            let offset = base
                .checked_add_signed(i64::from(word(trun, 8)? as i32))
                .ok_or("run outside the file")?;
            let mut samples = Vec::with_capacity(count);
            for at in (12..trun.len()).step_by(each) {
                samples.push(Sample {
                    duration: word(trun, at)?,
                    size: word(trun, at + 4)?,
                    sync: word(trun, at + 8)? & 0x1_0000 == 0,
                    composition: if each == 16 {
                        word(trun, at + 12)? as i32
                    } else {
                        0
                    },
                });
            }
            if count > 0 {
                runs.push(Run {
                    track,
                    offset,
                    samples,
                });
            }
        }
        Ok(())
    }

    /// Adds the runs of a `moof`, whose samples must lie in `data`, its `mdat`.
    pub(super) fn take<E: From<&'static str>>(
        &mut self,
        mut runs: Vec<Run>,
        data: Range<u64>,
        mut read: impl FnMut(u64, &mut [u8]) -> std::result::Result<(), E>,
    ) -> std::result::Result<(), E> {
        runs.sort_by_key(|run| run.offset);
        let mut free = data.start;
        for run in runs {
            let track = &mut self.tracks[run.track];
            let samples = &mut track.samples;
            if run.offset < free {
                return Err("samples outside their data".into());
            }
            if samples.sizes.len() + run.samples.len() > MAX_SAMPLES {
                return Err("too many samples".into());
            }
            let mut at = run.offset;
            samples.chunks.push((at, run.samples.len() as u32));
            for sample in run.samples {
                let end = at.checked_add(u64::from(sample.size));
                let end = end.filter(|&end| end <= data.end);
                let end = end.ok_or("samples outside their data")?;
                let number = samples.sizes.len() as u32 + 1;
                // The sink also calls pictures clean that need earlier ones.
                let sync = track.video && sample.sync && starts_afresh(at..end, &mut read)?;
                if track.video && number == 1 && !sync {
                    return Err("the first picture is no key frame".into());
                }
                if sync {
                    samples.sync.push(number);
                }
                samples.sizes.push(sample.size);
                repeat(&mut samples.durations, sample.duration);
                repeat(&mut samples.compositions, sample.composition);
                samples.duration += u64::from(sample.duration);
                at = end;
            }
            free = at;
        }
        Ok(())
    }
}

/// Whether the first slice of the picture in `sample` is an IDR one; only the headers of its
/// NAL units are read.
fn starts_afresh<E: From<&'static str>>(
    sample: Range<u64>,
    read: &mut impl FnMut(u64, &mut [u8]) -> std::result::Result<(), E>,
) -> std::result::Result<bool, E> {
    let mut at = sample.start;
    for _ in 0..MAX_UNITS {
        if at.saturating_add(5) > sample.end {
            break;
        }
        let mut head = [0; 5];
        read(at, &mut head)?;
        match head[4] & 0x1F {
            5 => return Ok(true),
            1..=4 => return Ok(false),
            _ => {}
        }
        let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
        at = at.saturating_add(4 + u64::from(length));
    }
    Err("a picture without a slice".into())
}
