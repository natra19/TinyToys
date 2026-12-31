//! Built files, also damaged ones and ones past 4 GB, which only exist as their headers.

use std::collections::BTreeMap;

use super::{Plan, Switch, plan};

fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut data = (8 + body.len() as u32).to_be_bytes().to_vec();
    data.extend(name);
    data.extend(body);
    data
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn join(parts: &[Vec<u8>]) -> Vec<u8> {
    parts.concat()
}

fn track(id: u32, kind: &[u8; 4], scale: u32) -> Vec<u8> {
    let video = kind == b"vide";
    let entry = if video {
        let mut entry = vec![0; 78];
        entry.extend(boxed(b"avcC", &[1, 100, 0, 20, 0xFF, 0xE0, 0]));
        boxed(b"avc1", &entry)
    } else {
        boxed(b"mp4a", &[0; 28])
    };
    let empty = |name| boxed(name, &[0; 8]);
    let stbl = join(&[
        boxed(b"stsd", &join(&[words(&[0, 1]), entry])),
        empty(b"stts"),
        empty(b"stsc"),
        boxed(b"stsz", &[0; 12]),
        empty(b"stco"),
        empty(b"stss"),
    ]);
    let minf = join(&[
        boxed(if video { b"vmhd" } else { b"smhd" }, &[0; 8]),
        boxed(b"dinf", &[]),
        boxed(b"stbl", &stbl),
    ]);
    let mut hdlr = words(&[0, 0]);
    hdlr.extend(kind);
    let mdia = join(&[
        boxed(b"mdhd", &words(&[0, 0, 0, scale, 0, 0])),
        boxed(b"hdlr", &hdlr),
        boxed(b"minf", &minf),
    ]);
    let tkhd = boxed(b"tkhd", &words(&[1, 0, 0, id, 0, 0]));
    boxed(b"trak", &join(&[tkhd, boxed(b"mdia", &mdia)]))
}

/// A picture: its NAL unit type and a length of 10 bytes.
fn picture(kind: u8) -> Vec<u8> {
    let mut data = 6u32.to_be_bytes().to_vec();
    data.extend([kind, 0, 0, 0, 0, 0]);
    data
}

/// A file as the sink writes it, sparse: fragments may lie far apart.
struct File {
    parts: BTreeMap<u64, Vec<u8>>,
    length: u64,
    fragments: u32,
}

impl File {
    fn new() -> Self {
        let moov = join(&[
            boxed(b"mvhd", &words(&[0, 0, 0, 48_000, 0])),
            track(1, b"vide", 30_000),
            track(2, b"soun", 48_000),
            boxed(b"mvex", &[]),
        ]);
        let mut file = Self {
            parts: BTreeMap::new(),
            length: 0,
            fragments: 0,
        };
        file.push(boxed(b"ftyp", b"mp42"));
        file.push(boxed(b"moov", &moov));
        file
    }

    fn push(&mut self, data: Vec<u8>) {
        let length = data.len() as u64;
        self.parts.insert(self.length, data);
        self.length += length;
    }

    /// A box that is only a header with a 64-bit size.
    fn gap(&mut self, size: u64) {
        let moof = self.fragment_of(&[], &[]);
        self.push(moof);
        let mut head = words(&[1]);
        head.extend(b"mdat");
        head.extend(size.to_be_bytes());
        self.parts.insert(self.length, head);
        self.length += size;
    }

    fn fragment_of(&mut self, pictures: &[(u8, bool)], sounds: &[u32]) -> Vec<u8> {
        self.fragments += 1;
        // Sizes of the boxes do not depend on the offsets in them.
        let moof = |base: u64| {
            let run = |id: u32, offset: u32, samples: Vec<u32>, count: usize| {
                let mut tfhd = words(&[1, id]);
                tfhd.extend(base.to_be_bytes());
                tfhd.extend([0; 4]);
                let mut trun = words(&[0x0100_0F01, count as u32, offset]);
                trun.extend(words(&samples));
                let traf = join(&[boxed(b"tfhd", &tfhd), boxed(b"trun", &trun)]);
                boxed(b"traf", &traf)
            };
            let video = pictures
                .iter()
                .flat_map(|&(_, sync)| [1000, 10, if sync { 0 } else { 0x1_0000 }, 0])
                .collect();
            let audio = sounds.iter().flat_map(|&s| [1024, s, 0, 0]).collect();
            let mut body = boxed(b"mfhd", &words(&[0, self.fragments]));
            if !pictures.is_empty() {
                body.extend(run(1, 0, video, pictures.len()));
            }
            if !sounds.is_empty() {
                body.extend(run(2, 10 * pictures.len() as u32, audio, sounds.len()));
            }
            boxed(b"moof", &body)
        };
        let size = moof(0).len() as u64;
        moof(self.length + size + 8)
    }

    /// Pictures as `(NAL type, called clean)`, then sound samples of the given sizes.
    fn fragment(mut self, pictures: &[(u8, bool)], sounds: &[u32]) -> Self {
        let moof = self.fragment_of(pictures, sounds);
        self.push(moof);
        let mut data: Vec<u8> = pictures.iter().flat_map(|&(k, _)| picture(k)).collect();
        data.resize(data.len() + sounds.iter().sum::<u32>() as usize, 7);
        self.push(boxed(b"mdat", &data));
        self
    }

    fn plan(&self) -> Plan {
        plan(self.length, |at, into| {
            into.fill(0);
            let (&start, part) = self.parts.range(..=at).next_back().ok_or(())?;
            let from = (at - start) as usize;
            let have = part.get(from..).unwrap_or_default();
            let n = have.len().min(into.len());
            into[..n].copy_from_slice(&have[..n]);
            Ok::<_, ()>(())
        })
        .unwrap()
    }

    fn switch(&self) -> Switch {
        match self.plan() {
            Plan::Switch(switch) => switch,
            other => panic!("{other:?}"),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.parts.values().flatten().copied().collect()
    }
}

/// The content of the `n`th box with this name anywhere in the index.
fn find<'a>(index: &'a [u8], name: &[u8; 4], n: usize) -> Option<&'a [u8]> {
    let at = index.windows(4).enumerate().filter(|(_, w)| w == name);
    let at = at.map(|(at, _)| at).nth(n)?;
    let size = u32::from_be_bytes(index[at - 4..at].try_into().unwrap()) as usize;
    Some(&index[at + 4..at - 4 + size])
}

fn read_words(data: &[u8]) -> Vec<u32> {
    data.chunks(4)
        .map(|w| u32::from_be_bytes(w.try_into().unwrap()))
        .collect()
}

fn two_fragments() -> File {
    File::new()
        // a clean point that is no IDR picture is not one
        .fragment(&[(5, true), (1, false), (1, true)], &[4, 5])
        .fragment(&[(5, true), (1, false)], &[6])
}

#[test]
fn the_tables_say_what_the_fragments_did() {
    let file = two_fragments();
    let switch = file.switch();
    let index = &switch.index;
    let table = |name, n| read_words(find(index, name, n).unwrap());
    assert_eq!(table(b"stts", 0), [0, 1, 5, 1000]);
    assert_eq!(table(b"stts", 1), [0, 1, 3, 1024]);
    assert_eq!(table(b"stss", 0), [0, 2, 1, 4]);
    assert!(find(index, b"stss", 1).is_none());
    assert!(find(index, b"ctts", 0).is_none());
    assert!(find(index, b"mvex", 0).is_none());
    assert_eq!(table(b"stsc", 0), [0, 2, 1, 3, 1, 2, 2, 1]);
    assert_eq!(table(b"stsz", 1), [0, 0, 3, 4, 5, 6]);
    // video: 5000 of 30000 a second, sound: 3072 of 48000; in movie units 8000 and 3072
    assert_eq!(table(b"mdhd", 0)[4], 5000);
    assert_eq!(table(b"tkhd", 0)[5], 8000);
    assert_eq!(table(b"tkhd", 1)[5], 3072);
    assert_eq!(table(b"mvhd", 0)[4], 8000);
    // every chunk is where its data is
    let bytes = file.bytes();
    let places = table(b"stco", 0);
    assert_eq!(&bytes[places[2] as usize..][..10], picture(5).as_slice());
    assert_eq!(&bytes[places[3] as usize..][..10], picture(5).as_slice());
    // the header takes in everything from the old moov to the new one
    assert_eq!(switch.at, 12);
    let size = u64::from_be_bytes(switch.header[8..].try_into().unwrap());
    assert_eq!(switch.at + size, file.length);
}

#[test]
fn a_switched_file_is_done_and_one_past_4_gb_has_long_offsets() {
    let file = two_fragments();
    let switch = file.switch();
    let mut bytes = file.bytes();
    bytes.extend(&switch.index);
    bytes[12..28].copy_from_slice(&switch.header);
    let done = plan(bytes.len() as u64, |at, into| {
        into.copy_from_slice(&bytes[at as usize..][..into.len()]);
        Ok::<_, ()>(())
    });
    assert_eq!(done, Ok(Plan::Done));

    let mut file = File::new().fragment(&[(5, true)], &[4]);
    file.gap(5 << 30);
    let file = file.fragment(&[(5, true)], &[4]);
    let switch = file.switch();
    assert!(find(&switch.index, b"stco", 0).is_none());
    let places = read_words(find(&switch.index, b"co64", 0).unwrap());
    let second = u64::from(places[4]) << 32 | u64::from(places[5]);
    assert!(second > 5 << 30 && second < file.length);
    let size = u64::from_be_bytes(switch.header[8..].try_into().unwrap());
    assert_eq!(switch.at + size, file.length);
}

#[test]
fn anything_unexpected_is_refused_and_nothing_panics() {
    let refused = |file: &File| matches!(file.plan(), Plan::Refused(_));
    assert!(refused(&File::new()));
    assert!(refused(&File::new().fragment(&[(1, true)], &[4])));
    assert!(refused(&File::new().fragment(&[(5, true)], &[])));
    let mut extra = two_fragments();
    extra.push(boxed(b"wide", &[]));
    assert!(refused(&extra));
    let mut unfinished = two_fragments();
    unfinished.length -= 1;
    assert!(refused(&unfinished));

    // every length, and every byte changed: refused or a plan, never a panic or a read past
    // the end
    let whole = two_fragments().bytes();
    let try_on = |bytes: &[u8]| {
        plan(bytes.len() as u64, |at, into| {
            let found = bytes.get(at as usize..).and_then(|b| b.get(..into.len()));
            into.copy_from_slice(found.ok_or("read past the end")?);
            Ok::<_, &str>(())
        })
    };
    for length in 0..whole.len() {
        assert!(try_on(&whole[..length]).is_ok(), "{length}");
    }
    for at in 0..whole.len() {
        for value in [0, 1, 0x7F, 0xFF] {
            let mut bytes = whole.clone();
            bytes[at] = value;
            assert!(try_on(&bytes).is_ok(), "{at} {value}");
        }
    }
}
