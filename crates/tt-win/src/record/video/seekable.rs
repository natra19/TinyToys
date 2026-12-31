//! The last step of a recording: its fragmented file becomes a normal, seekable MP4 in place.
//! The index is appended and flushed, then 16 bytes switch over. Until that write the file is
//! the fragmented one with a box after it, which recovery cuts off again.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::FileExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use tt_core::capture::record::seekable::{Plan, plan};

/// The file as this step uses it; a failing one in tests.
pub(crate) trait Disk {
    fn length(&mut self) -> io::Result<u64>;
    fn read_at(&mut self, at: u64, into: &mut [u8]) -> io::Result<()>;
    fn write_at(&mut self, at: u64, data: &[u8]) -> io::Result<()>;
    /// Returns when what was written is on the disk.
    fn sync(&mut self) -> io::Result<()>;
    fn set_length(&mut self, length: u64) -> io::Result<()>;
}

impl Disk for File {
    fn length(&mut self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }

    fn read_at(&mut self, mut at: u64, mut into: &mut [u8]) -> io::Result<()> {
        while !into.is_empty() {
            match self.seek_read(into, at)? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                read => {
                    into = &mut into[read..];
                    at += read as u64;
                }
            }
        }
        Ok(())
    }

    fn write_at(&mut self, mut at: u64, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            match self.seek_write(data, at)? {
                0 => return Err(io::ErrorKind::WriteZero.into()),
                written => {
                    data = &data[written..];
                    at += written as u64;
                }
            }
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.sync_all()
    }

    fn set_length(&mut self, length: u64) -> io::Result<()> {
        self.set_len(length)
    }
}

/// Makes the file normal. `Ok(false)`: it is not as expected and was not touched. On an error
/// it is put back as it was, as far as the disk allows.
pub(crate) fn switch(disk: &mut impl Disk) -> io::Result<bool> {
    let length = disk.length()?;
    let switch = match plan(length, |at, into| disk.read_at(at, into))? {
        Plan::Switch(switch) => switch,
        Plan::Done => return Ok(true),
        Plan::Refused(why) => {
            tracing::warn!(why, "the recording stays fragmented");
            return Ok(false);
        }
    };
    let mut old = [0; 16];
    disk.read_at(switch.at, &mut old)?;
    if let Err(error) = disk
        .write_at(length, &switch.index)
        .and_then(|()| disk.sync())
    {
        // What was appended is of no use; left behind, it does no harm either.
        let _ = disk.set_length(length);
        return Err(error);
    }
    if let Err(error) = disk
        .write_at(switch.at, &switch.header)
        .and_then(|()| disk.sync())
    {
        // The index goes only when the old start is surely back.
        if disk
            .write_at(switch.at, &old)
            .and_then(|()| disk.sync())
            .is_ok()
        {
            let _ = disk.set_length(length);
        }
        return Err(error);
    }
    Ok(true)
}

/// [`switch`] on a finished part file. Nothing that goes wrong stops the file from being saved.
pub(crate) fn make_seekable(path: &Path) {
    let done = catch_unwind(AssertUnwindSafe(|| {
        let mut file = OpenOptions::new().read(true).write(true).open(path)?;
        switch(&mut file)
    }));
    match done {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => tracing::warn!(%error, "the recording stays fragmented"),
        Err(_) => tracing::error!("the recording stays fragmented: a panic"),
    }
}
