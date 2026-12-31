//! Turns the index of a finished fragmented recording into that of a normal MP4: one `moov`
//! with sample tables, made from the `moof` boxes of our own file, to be appended at its end.
//! Writing 16 bytes over the start of the old `moov` then makes one `mdat` of the old `moov`
//! and all fragments. No sample moves.
//!
//! Only the shape Windows' fragmented MP4 sink writes is accepted. Anything else is refused,
//! and the file stays fragmented. Every number is checked: recovery reads damaged files.

mod movie;
mod tables;
#[cfg(test)]
mod tests;

use movie::{Movie, Run};

/// Larger boxes are not ones our recordings have.
const MAX_MOOV: u64 = 1 << 20;
const MAX_MOOF: u64 = 1 << 22;
/// A sector: the switch is one write inside it.
const SECTOR: u64 = 512;

/// How to make the file a normal one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Switch {
    /// Append these bytes at the end of the file and make sure they are on the disk.
    pub index: Vec<u8>,
    /// Then write `header` at this place.
    pub at: u64,
    pub header: [u8; 16],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Switch(Switch),
    /// The file is a normal one already.
    Done,
    /// Something is not as expected: leave the file as it is.
    Refused(&'static str),
}

enum Stop<E> {
    Read(E),
    Refused(&'static str),
}

impl<E> From<&'static str> for Stop<E> {
    fn from(why: &'static str) -> Self {
        Stop::Refused(why)
    }
}

struct Head {
    name: [u8; 4],
    /// Bytes of the header, and of the whole box.
    head: u64,
    size: u64,
}

fn head<E>(
    at: u64,
    length: u64,
    read: &mut impl FnMut(u64, &mut [u8]) -> Result<(), E>,
) -> Result<Head, Stop<E>> {
    let mut bytes = [0; 16];
    let left = length - at;
    if left < 8 {
        return Err("bytes after the last box".into());
    }
    read(at, &mut bytes[..8]).map_err(Stop::Read)?;
    let mut size = u64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    let name = [bytes[4], bytes[5], bytes[6], bytes[7]];
    let mut head = 8;
    if size == 1 {
        if left < 16 {
            return Err("unfinished box".into());
        }
        read(at + 8, &mut bytes[8..]).map_err(Stop::Read)?;
        size = u64::from_be_bytes(std::array::from_fn(|i| bytes[8 + i]));
        head = 16;
    }
    if size < head || size > left {
        return Err("unfinished box".into());
    }
    Ok(Head { name, head, size })
}

fn body<E>(
    at: u64,
    found: &Head,
    most: u64,
    read: &mut impl FnMut(u64, &mut [u8]) -> Result<(), E>,
) -> Result<Vec<u8>, Stop<E>> {
    if found.size > most {
        return Err("box too large".into());
    }
    let mut body = vec![0; (found.size - found.head) as usize];
    read(at + found.head, &mut body).map_err(Stop::Read)?;
    Ok(body)
}

/// Looks through a `length` byte file. `read` fills the buffer from an offset; its error is
/// handed on.
pub fn plan<E>(
    length: u64,
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), E>,
) -> Result<Plan, E> {
    match walk(length, &mut read) {
        Ok(plan) => Ok(plan),
        Err(Stop::Refused(why)) => Ok(Plan::Refused(why)),
        Err(Stop::Read(error)) => Err(error),
    }
}

fn walk<E>(
    length: u64,
    read: &mut impl FnMut(u64, &mut [u8]) -> Result<(), E>,
) -> Result<Plan, Stop<E>> {
    let mut at = 0;
    let mut movie: Option<(u64, Movie)> = None;
    // The runs of a `moof` whose `mdat` is next.
    let mut open: Option<Vec<Run>> = None;
    let (mut fragments, mut media_first) = (0u32, false);
    while at < length {
        let found = head(at, length, read)?;
        if at == 0 && &found.name != b"ftyp" {
            return Err("no ftyp".into());
        }
        match (&found.name, &mut movie) {
            (b"ftyp", None) if at == 0 => {}
            (b"uuid" | b"pdin" | b"free" | b"skip", None) => {}
            (b"mdat", None) => media_first = true,
            (b"moov", None) => {
                let body = body(at, &found, MAX_MOOV, read)?;
                if media_first && !movie::has(&body, b"mvex") {
                    return Ok(Plan::Done);
                }
                if media_first {
                    return Err("data before the moov".into());
                }
                movie = Some((at, Movie::parse(&body)?));
            }
            (b"moof", Some((_, movie))) if open.is_none() => {
                fragments = fragments.checked_add(1).ok_or("too many fragments")?;
                open = Some(movie.fragment(&body(at, &found, MAX_MOOF, read)?, fragments)?);
            }
            (b"mdat", Some((_, movie))) => {
                let runs = open.take().ok_or("data without a moof")?;
                movie.take(runs, at + found.head..at + found.size, |at, into| {
                    read(at, into).map_err(Stop::Read)
                })?;
            }
            (b"mfra", Some(_)) if open.is_none() && at + found.size == length => {}
            _ => return Err("unexpected box".into()),
        }
        at += found.size;
    }
    let (moov_at, movie) = movie.ok_or("no moov")?;
    if open.is_some() || fragments == 0 {
        return Err("no complete fragment at the end".into());
    }
    if moov_at / SECTOR != (moov_at + 15) / SECTOR {
        return Err("the header would cross a sector".into());
    }
    let mut header = [0; 16];
    header[..4].copy_from_slice(&1u32.to_be_bytes());
    header[4..8].copy_from_slice(b"mdat");
    header[8..].copy_from_slice(&(length - moov_at).to_be_bytes());
    Ok(Plan::Switch(Switch {
        index: tables::moov(&movie)?,
        at: moov_at,
        header,
    }))
}
