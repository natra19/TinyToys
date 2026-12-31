//! The day files in a folder the caller gives. Only regular files named `YYYY-MM-DD.tth` are
//! read, written or deleted. Nothing is created before the first append.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

use super::Record;
use super::day::Day;
use super::format::{self, End, NameTable};

/// `FILE_SHARE_READ | FILE_SHARE_DELETE`: a second instance cannot write while we do.
const SHARE_READ_AND_DELETE: u32 = 0x1 | 0x4;

/// A day of records is about 1 MB. A larger file is not ours and is left alone.
pub(crate) const MAX_FILE_BYTES: u64 = 32 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DayFile {
    pub(crate) day: Day,
    pub(crate) size: u64,
}

#[derive(Debug, Default)]
pub(crate) struct Loaded {
    /// In file order: by day, and within a day as written.
    pub(crate) records: Vec<Record>,
    /// Some file or part of one could not be read.
    pub(crate) unreadable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeleteReport {
    pub(crate) deleted: usize,
    pub(crate) failed: usize,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AppendCause {
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the day's file is not a history file of this version")]
    Foreign,
}

#[derive(Debug, thiserror::Error)]
#[error("couldn't append to the history: {cause}")]
pub(crate) struct AppendError {
    /// How many records from the start of the batch are on disk; keep the rest.
    pub(crate) written: usize,
    pub(crate) cause: AppendCause,
}

/// What is known about the file last appended to, so that it is not read again.
struct Tail {
    day: Day,
    len: u64,
    names: NameTable,
}

/// Used by one writer. Readers may use their own `Store` on the same folder.
pub(crate) struct Store {
    dir: PathBuf,
    tail: Option<Tail>,
}

impl Store {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir, tail: None }
    }

    /// Records with a time before 1970 or after 9999 are dropped.
    pub(crate) fn append(&mut self, records: &[Record]) -> Result<(), AppendError> {
        let mut written = 0;
        for run in records.chunk_by(|a, b| Day::of(a.time_ms) == Day::of(b.time_ms)) {
            self.append_day(Day::of(run[0].time_ms), run)
                .map_err(|cause| AppendError { written, cause })?;
            written += run.len();
        }
        Ok(())
    }

    fn append_day(&mut self, day: Day, records: &[Record]) -> Result<(), AppendCause> {
        if !records.iter().any(|r| format::storable_time(r.time_ms)) {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(day.file_name());
        if fs::symlink_metadata(&path).is_ok_and(|found| !found.is_file()) {
            return Err(AppendCause::Foreign);
        }
        // Dropped on any error below, so that the next append reads the file again.
        let cached = self.tail.take();
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(SHARE_READ_AND_DELETE)
            .open(&path)?;
        let len = file.metadata()?.len();
        let (good, mut names) = match cached {
            Some(tail) if tail.day == day && tail.len == len => (len, tail.names),
            _ => scan_for_append(&mut file, len)?,
        };
        if good != len {
            file.set_len(good)?;
        }
        file.seek(SeekFrom::Start(good))?;

        let mut bytes = Vec::new();
        if good == 0 {
            bytes.extend_from_slice(&format::header());
        }
        for record in records.iter().filter(|r| format::storable_time(r.time_ms)) {
            format::encode_record(&mut bytes, record, &mut names);
        }
        if let Err(error) = file.write_all(&bytes) {
            // Best effort: a partial frame is also cut by the next append.
            let _ = file.set_len(good);
            return Err(error.into());
        }
        self.tail = Some(Tail {
            day,
            len: good + bytes.len() as u64,
            names,
        });
        Ok(())
    }

    /// Oldest first. A folder that does not exist has no files.
    pub(crate) fn files(&self) -> io::Result<Vec<DayFile>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(day) = entry.file_name().to_str().and_then(Day::from_file_name) else {
                continue;
            };
            // A file deleted since the listing is no longer there to count.
            let Ok(found) = entry.metadata() else {
                continue;
            };
            if found.is_file() {
                files.push(DayFile {
                    day,
                    size: found.len(),
                });
            }
        }
        files.sort_by_key(|file| file.day);
        Ok(files)
    }

    pub(crate) fn total_size(&self) -> io::Result<u64> {
        Ok(self.files()?.iter().map(|file| file.size).sum())
    }

    /// The records from `from_ms` to `to_ms`, both included.
    pub(crate) fn read(&self, from_ms: i64, to_ms: i64) -> io::Result<Loaded> {
        let mut records = Vec::new();
        let unreadable = self.visit(from_ms, to_ms, &mut |record| records.push(record))?;
        Ok(Loaded {
            records,
            unreadable,
        })
    }

    /// As [`Store::read`], one record at a time, with one day's file in memory. Returns
    /// whether something could not be read.
    pub(crate) fn visit(
        &self,
        from_ms: i64,
        to_ms: i64,
        each: &mut dyn FnMut(Record),
    ) -> io::Result<bool> {
        let days = Day::of(from_ms)..=Day::of(to_ms);
        let mut unreadable = false;
        for found in self.files()?.iter().filter(|f| days.contains(&f.day)) {
            if found.size > MAX_FILE_BYTES {
                unreadable = true;
                continue;
            }
            let bytes = match read_bounded(&self.dir.join(found.day.file_name())) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "couldn't read a history file");
                    unreadable = true;
                    continue;
                }
            };
            let scan = format::scan(&bytes);
            unreadable |= matches!(scan.end, End::Corrupt | End::Foreign);
            let wanted = |r: &Record| (from_ms..=to_ms).contains(&r.time_ms);
            scan.records.into_iter().filter(wanted).for_each(&mut *each);
        }
        Ok(unreadable)
    }

    /// Deletes the files of these days.
    pub(crate) fn delete(&mut self, days: &[Day]) -> DeleteReport {
        let mut report = DeleteReport::default();
        for day in days {
            match fs::remove_file(self.dir.join(day.file_name())) {
                Ok(()) => report.deleted += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "couldn't delete a history file");
                    report.failed += 1;
                }
            }
        }
        self.tail = None;
        report
    }

    /// Deletes every day file, of any version.
    pub(crate) fn clear(&mut self) -> io::Result<DeleteReport> {
        let days: Vec<Day> = self.files()?.iter().map(|file| file.day).collect();
        Ok(self.delete(&days))
    }
}

fn read_bounded(path: &std::path::Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_FILE_BYTES)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Where to go on writing, and the names the file already has.
fn scan_for_append(file: &mut File, len: u64) -> Result<(u64, NameTable), AppendCause> {
    if len > MAX_FILE_BYTES {
        return Err(AppendCause::Foreign);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let scan = format::scan(&bytes);
    if scan.end == End::Foreign {
        return Err(AppendCause::Foreign);
    }
    Ok((scan.good_len as u64, scan.names))
}

#[cfg(test)]
mod tests;
