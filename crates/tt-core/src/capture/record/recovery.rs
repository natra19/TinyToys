//! What can be saved of a video whose writer did not finish. A fragmented MP4 is a `moov` box
//! followed by pairs of `moof` and `mdat`; everything up to the last complete pair plays.
//! A finished one is turned into `mdat` and `moov` (see [`super::seekable`]), which plays whole.

/// Added to the name of a file that is being written.
pub const PART_SUFFIX: &str = ".part";

/// The name a recording has while it is written.
pub fn part_name(name: &str) -> String {
    format!("{name}{PART_SUFFIX}")
}

/// The name a recovered recording gets, from the name of its part file.
pub fn recovered_name(part: &str) -> String {
    let name = part.strip_suffix(PART_SUFFIX).unwrap_or(part);
    crate::capture::names::with_note(name, "recovered")
}

/// What a file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scan {
    /// This many leading bytes play; what follows is at most an unfinished box.
    Playable(u64),
    /// Nothing but the start of a header: there is no picture and no sound in it.
    Empty,
    /// Anything else. The file must be left as it is.
    Unclear,
}

/// Looks through a `length` byte file. `read` fills the buffer from an offset; its error is
/// handed on, so that a file that could not be read is never taken for a short one.
pub fn scan<E>(
    length: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), E>,
) -> Result<Scan, E> {
    let (mut at, mut playable) = (0u64, None);
    let (mut header_seen, mut fragment_open) = (false, false);
    let (mut media_seen, mut strange) = (false, false);
    let mut moof_seen = false;
    while at + 8 <= length {
        let mut head = [0u8; 8];
        read(at, &mut head)?;
        let size = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let (size, smallest) = if size == 1 {
            if at + 16 > length {
                break;
            }
            let mut large = [0u8; 8];
            read(at + 8, &mut large)?;
            (u64::from_be_bytes(large), 16)
        } else {
            (size, 8)
        };
        // Also zero, "up to the end", which the sink never writes: not an unfinished box.
        if size < smallest {
            strange = true;
            playable = None;
            break;
        }
        media_seen |= &head[4..] == b"mdat";
        // Also an unfinished box must be one of ours to count as an unfinished box.
        strange |= !matches!(
            &head[4..],
            b"ftyp" | b"moov" | b"moof" | b"mdat" | b"mfra" | b"uuid" | b"pdin" | b"free" | b"skip"
        );
        let Some(end) = at.checked_add(size).filter(|&e| e <= length) else {
            break;
        };
        match &head[4..] {
            // A finished recording, turned into a normal file: its index follows its data.
            b"moov" if media_seen && !moof_seen => playable = Some(end),
            b"moov" => header_seen = true,
            b"moof" => {
                moof_seen = true;
                fragment_open = header_seen;
            }
            b"mdat" if fragment_open => {
                playable = Some(end);
                fragment_open = false;
            }
            // The index a finished file may end with.
            b"mfra" if playable.is_some() => playable = Some(end),
            _ => {}
        }
        at = end;
    }
    Ok(match playable {
        Some(end) => Scan::Playable(end),
        None if strange || media_seen => Scan::Unclear,
        None => Scan::Empty,
    })
}
