//! Fetching one file of the plan into memory and checking it.

use std::io::{self, Read};
use std::time::Duration;

use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};

use super::plan::PlanFile;
use crate::http::{Cancel, HttpError, HttpErrorKind, Proxy, Request, Response, Session};

/// The longest silence of a server.
const SILENCE: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("cancelled")]
    Cancelled,
    #[error("the connection failed: {0}")]
    Network(HttpError),
    /// Another status than asked for: a redirect, an error page, a server without ranges.
    #[error("the server answered {0}")]
    Refused(u16),
    /// Wrong length, range, or checksum.
    #[error("a downloaded file is not the expected one")]
    Mismatch,
    #[error("the disk is full")]
    DiskFull,
    #[error("the folder cannot be written: {0}")]
    Folder(io::ErrorKind),
    /// Another install or removal is running, or a file is in use.
    #[error("Tesseract is in use")]
    Busy,
    /// The folder holds a file that is not of the plan, so nothing could be put in its place.
    /// The path is for the user; the message leaves it out.
    #[error("the engine folder holds other files")]
    Occupied(std::path::PathBuf),
}

impl From<HttpError> for InstallError {
    fn from(error: HttpError) -> Self {
        match error.kind {
            HttpErrorKind::Cancelled => Self::Cancelled,
            _ => Self::Network(error),
        }
    }
}

impl From<io::Error> for InstallError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            kind => Self::Folder(kind),
        }
    }
}

pub(super) struct Downloader<'a> {
    pub session: Session,
    pub proxy: &'a Proxy,
    pub cancel: &'a Cancel,
}

impl Downloader<'_> {
    /// The unpacked, verified content. `received` gets the size of each part as it arrives.
    pub fn fetch(
        &self,
        file: &PlanFile,
        received: &mut dyn FnMut(u64),
    ) -> Result<Vec<u8>, InstallError> {
        let source = &file.source;
        let mut request = Request::new(source.https, source.host.clone(), source.port);
        request.target = source.target.clone();
        request.proxy = self.proxy.clone();
        request.timeout = SILENCE;
        request
            .headers
            .push(("User-Agent".to_owned(), "ocr-download/1.0".to_owned()));
        if let Some((offset, length)) = source.range {
            let last = offset + length - 1;
            request
                .headers
                .push(("Range".to_owned(), format!("bytes={offset}-{last}")));
        }
        let mut response = self.session.send(&request, self.cancel, &mut |_| {})?;
        check_head(&response, source.range)?;
        let expected = file.packed_size();
        let mut packed = Vec::new();
        while let Some(chunk) = response.chunk()? {
            if packed.len() as u64 + chunk.len() as u64 > expected {
                return Err(InstallError::Mismatch);
            }
            packed.extend_from_slice(chunk);
            received(chunk.len() as u64);
        }
        if packed.len() as u64 != expected {
            return Err(InstallError::Mismatch);
        }
        let content = if source.deflated {
            unpack(&packed, file.size)?
        } else {
            packed
        };
        verify(&content, file)?;
        Ok(content)
    }
}

fn check_head(response: &Response, range: Option<(u64, u64)>) -> Result<(), InstallError> {
    let head = response.head();
    let wanted = if range.is_some() { 206 } else { 200 };
    if head.status != wanted {
        return Err(InstallError::Refused(head.status));
    }
    if let Some((offset, length)) = range {
        let expected = format!("bytes {offset}-{}/", offset + length - 1);
        let sent = head.header("Content-Range").unwrap_or_default();
        if !sent.starts_with(expected.as_bytes()) {
            return Err(InstallError::Mismatch);
        }
    }
    Ok(())
}

/// Never more than `size` bytes, plus the one that proves too many.
fn unpack(packed: &[u8], size: u64) -> Result<Vec<u8>, InstallError> {
    let mut out = Vec::new();
    DeflateDecoder::new(packed)
        .take(size + 1)
        .read_to_end(&mut out)
        .map_err(|_| InstallError::Mismatch)?;
    Ok(out)
}

fn verify(content: &[u8], file: &PlanFile) -> Result<(), InstallError> {
    let right = content.len() as u64 == file.size && sha256(content) == file.sha256;
    right.then_some(()).ok_or(InstallError::Mismatch)
}

pub(super) fn sha256(content: &[u8]) -> [u8; 32] {
    Sha256::digest(content).into()
}
