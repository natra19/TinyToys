//! A second, plain reading of the sample tables, to check them against what Windows reads.

use std::path::Path;

use super::{Encoded, content};

/// Name and content of the boxes in `data`.
fn boxes(mut data: &[u8]) -> Vec<(String, &[u8])> {
    let mut found = Vec::new();
    while !data.is_empty() {
        let mut size = u32::from_be_bytes(data[..4].try_into().unwrap()) as usize;
        let name = String::from_utf8_lossy(&data[4..8]).into_owned();
        let mut head = 8;
        if size == 1 {
            size = u64::from_be_bytes(data[8..16].try_into().unwrap()) as usize;
            head = 16;
        }
        found.push((name, &data[head..size]));
        data = &data[size..];
    }
    found
}

fn one<'a>(data: &'a [u8], name: &str) -> Option<&'a [u8]> {
    boxes(data).into_iter().find(|b| b.0 == name).map(|b| b.1)
}

fn words(data: &[u8]) -> Vec<u32> {
    data.as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_be_bytes(*w))
        .collect()
}

/// The file is `mdat` and one complete `moov`, and each track's tables lead to the bytes and
/// lengths that were read.
pub(super) fn check(path: &Path, streams: &[Vec<Encoded>]) {
    let file = std::fs::read(path).unwrap();
    let top = boxes(&file);
    let names: Vec<_> = top.iter().map(|b| b.0.as_str()).collect();
    assert_eq!(names, ["ftyp", "uuid", "pdin", "mdat", "moov"]);
    let moov = top[4].1;
    assert!(one(moov, "mvex").is_none());
    let movie_scale = words(one(moov, "mvhd").unwrap())[5];
    let tracks: Vec<_> = boxes(moov).into_iter().filter(|b| b.0 == "trak").collect();
    assert_eq!(tracks.len(), streams.len());
    for ((_, trak), samples) in tracks.iter().zip(streams) {
        let mdia = one(trak, "mdia").unwrap();
        let mdhd = words(one(mdia, "mdhd").unwrap());
        let (scale, duration) = (mdhd[3], mdhd[4]);
        let video = &one(mdia, "hdlr").unwrap()[8..12] == b"vide";
        let stbl = one(one(mdia, "minf").unwrap(), "stbl").unwrap();
        let table = |name| one(stbl, name).map(words);

        let stsz = table("stsz").unwrap();
        let sizes = &stsz[3..];
        assert_eq!((stsz[1], stsz[2] as usize), (0, samples.len()));
        let lengths: Vec<u32> = table("stts").unwrap()[2..]
            .chunks(2)
            .flat_map(|pair| std::iter::repeat_n(pair[1], pair[0] as usize))
            .collect();
        assert_eq!(lengths.len(), sizes.len());
        assert_eq!(lengths.iter().sum::<u32>(), duration);
        let shown = words(one(trak, "tkhd").unwrap())[5];
        let expected = u64::from(duration) * u64::from(movie_scale) / u64::from(scale);
        assert!(u64::from(shown).abs_diff(expected) <= 1);
        for (sample, &length) in samples.iter().zip(&lengths) {
            let ticks = i64::from(length) * 10_000_000 / i64::from(scale);
            assert!(sample.length.abs_diff(ticks) <= 1, "{sample:?} {ticks}");
        }

        let places = &table("stco").unwrap()[2..];
        let groups = table("stsc").unwrap()[2..].to_vec();
        let mut found = 0;
        for (index, &place) in places.iter().enumerate() {
            let group = groups.chunks(3).rfind(|g| g[0] as usize <= index + 1);
            let mut at = place as usize;
            for _ in 0..group.unwrap()[1] {
                let size = sizes[found] as usize;
                let stored = &file[at..at + size];
                let stored = if video {
                    content(&start_codes(stored))
                } else {
                    stored.to_vec()
                };
                assert!(stored == content(&samples[found].bytes), "sample {found}");
                at += size;
                found += 1;
            }
        }
        assert_eq!(found, samples.len());

        match table("stss") {
            Some(sync) => {
                assert!(video);
                assert_eq!(sync[2], 1);
                for &number in &sync[2..] {
                    assert!(has_idr(&samples[number as usize - 1].bytes), "{number}");
                }
                for (i, sample) in samples.iter().enumerate() {
                    assert_eq!(sample.clean, sync[2..].contains(&(i as u32 + 1)), "{i}");
                }
            }
            None => assert!(!video),
        }
    }
}

/// The file's 4-byte lengths as start codes.
fn start_codes(mut sample: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    while !sample.is_empty() {
        let length = u32::from_be_bytes(sample[..4].try_into().unwrap()) as usize;
        data.extend([0, 0, 0, 1]);
        data.extend(&sample[4..4 + length]);
        sample = &sample[4 + length..];
    }
    data
}

/// By start codes, as the reader hands H.264 out.
fn has_idr(sample: &[u8]) -> bool {
    sample
        .windows(4)
        .any(|w| w[..3] == [0, 0, 1] && w[3] & 0x1F == 5)
        || sample.get(4).is_some_and(|b| b & 0x1F == 5)
}
