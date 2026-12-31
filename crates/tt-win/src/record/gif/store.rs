//! The temporary file: the size, then one record a picture. A record is the start and end of
//! the picture and its RGB bytes, combined with the one before by exclusive or (so that what
//! did not change is zeros) and deflated.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::Duration;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

const MAGIC: &[u8; 4] = b"TTGF";

fn xor(into: &mut [u8], with: &[u8]) {
    for (a, b) in into.iter_mut().zip(with) {
        *a ^= b;
    }
}

pub(crate) struct Writer {
    file: BufWriter<File>,
    before: Vec<u8>,
}

impl Writer {
    /// The file must not exist.
    pub(crate) fn create(path: &Path, size: (u32, u32)) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create_new(path)?);
        file.write_all(MAGIC)?;
        file.write_all(&size.0.to_le_bytes())?;
        file.write_all(&size.1.to_le_bytes())?;
        Ok(Self {
            file,
            before: vec![0; size.0 as usize * size.1 as usize * 3],
        })
    }

    pub(crate) fn push(&mut self, rgb: Vec<u8>, start: Duration, end: Duration) -> io::Result<()> {
        let mut delta = rgb.clone();
        xor(&mut delta, &self.before);
        let mut packed = DeflateEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(&delta)?;
        let packed = packed.finish()?;
        let micros = |time: Duration| (time.as_micros() as u64).to_le_bytes();
        self.file.write_all(&micros(start))?;
        self.file.write_all(&micros(end))?;
        self.file.write_all(&(packed.len() as u32).to_le_bytes())?;
        self.file.write_all(&packed)?;
        self.before = rgb;
        Ok(())
    }

    pub(crate) fn finish(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(crate) struct Record {
    pub(crate) start: Duration,
    pub(crate) end: Duration,
    pub(crate) rgb: Vec<u8>,
}

pub(crate) struct Reader {
    file: BufReader<File>,
    pub(crate) size: (u32, u32),
    before: Vec<u8>,
    /// Bytes of the file, and those read.
    pub(crate) length: u64,
    pub(crate) read: u64,
}

impl Reader {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        let mut file = BufReader::new(file);
        let mut header = [0; 12];
        file.read_exact(&mut header)?;
        let number = |at: usize| u32::from_le_bytes(std::array::from_fn(|i| header[at + i]));
        let size = (number(4), number(8));
        // Only what this module writes: no side a GIF cannot hold, no huge picture.
        let sound = header[..4] == *MAGIC
            && (1..=u32::from(u16::MAX)).contains(&size.0)
            && (1..=u32::from(u16::MAX)).contains(&size.1)
            && u64::from(size.0) * u64::from(size.1) <= 1 << 26;
        if !sound {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            file,
            size,
            before: vec![0; size.0 as usize * size.1 as usize * 3],
            length,
            read: 12,
        })
    }

    /// `None` at the end, also when the last record is cut off.
    pub(crate) fn next(&mut self) -> io::Result<Option<Record>> {
        let mut head = [0; 20];
        if !whole(self.file.read_exact(&mut head))? {
            return Ok(None);
        }
        let time = |at: usize| {
            Duration::from_micros(u64::from_le_bytes(std::array::from_fn(|i| head[at + i])))
        };
        let packed = u64::from(u32::from_le_bytes(std::array::from_fn(|i| head[16 + i])));
        if packed > self.length.saturating_sub(self.read + 20) {
            return Ok(None);
        }
        let mut data = vec![0; packed as usize];
        if !whole(self.file.read_exact(&mut data))? {
            return Ok(None);
        }
        self.read += 20 + packed;
        let mut rgb = vec![0; self.before.len()];
        DeflateDecoder::new(data.as_slice()).read_exact(&mut rgb)?;
        xor(&mut rgb, &self.before);
        self.before.clone_from(&rgb);
        Ok(Some(Record {
            start: time(0),
            end: time(8),
            rgb,
        }))
    }
}

/// `false` when the file ended first.
fn whole(read: io::Result<()>) -> io::Result<bool> {
    match read {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}
