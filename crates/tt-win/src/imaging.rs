//! PNG and DIB conversion through the Windows Imaging Component.

use std::sync::OnceLock;

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICBitmapSource, IWICImagingFactory, WICBitmapEncoderNoCache, WICConvertBitmapSource,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage, IStream, STREAM_SEEK_CUR,
};
use windows::core::GUID;

use crate::clipboard::global;

/// Refuses absurd dimensions before allocating for them.
const MAX_PIXELS: u64 = 64 << 20;
const DIB_HEADER: usize = 40;
const FILE_HEADER: usize = 14;

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("image codec: {0}")]
    Os(#[from] windows::core::Error),
    #[error("the image data is not usable")]
    Invalid,
    #[error("the image is too large")]
    TooLarge,
}

/// Top-down 32-bit BGRA pixels.
pub(crate) struct Pixels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bgra: Vec<u8>,
}

pub(crate) fn factory() -> Result<IWICImagingFactory, ImageError> {
    static MTA: OnceLock<bool> = OnceLock::new();
    // Keeps the multithreaded apartment alive without choosing one for this
    // thread: the UI thread must stay free to become single-threaded.
    // SAFETY: the cookie is never released, on purpose.
    MTA.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
    // SAFETY: standard in-process COM activation.
    Ok(unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?)
}

/// Decodes any format Windows knows (PNG, BMP, JPEG, ...).
pub(crate) fn decode(bytes: &[u8]) -> Result<Pixels, ImageError> {
    let factory = factory()?;
    // SAFETY: the stream only reads `bytes`, and every object created here is
    // dropped before this function returns.
    unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder = factory.CreateDecoderFromStream(
            &stream,
            &GUID::zeroed(),
            WICDecodeMetadataCacheOnDemand,
        )?;
        let frame = decoder.GetFrame(0)?;
        let source: IWICBitmapSource =
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame)?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        if u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err(ImageError::TooLarge);
        }
        let mut bgra = vec![0; width as usize * height as usize * 4];
        source.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
        Ok(Pixels {
            width,
            height,
            bgra,
        })
    }
}

pub(crate) fn encode_png(pixels: &Pixels) -> Result<Vec<u8>, ImageError> {
    let factory = factory()?;
    // SAFETY: the memory stream owns its block; it is read back before the stream
    // is dropped.
    unsafe {
        let stream: IStream = CreateStreamOnHGlobal(Default::default(), true)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(ImageError::Invalid)?;
        frame.Initialize(None)?;
        frame.SetSize(pixels.width, pixels.height)?;
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut format)?;
        if format != GUID_WICPixelFormat32bppBGRA {
            return Err(ImageError::Invalid);
        }
        frame.WritePixels(pixels.height, pixels.width * 4, &pixels.bgra)?;
        frame.Commit()?;
        encoder.Commit()?;
        // The block behind the stream may be larger than what was written.
        let mut length = 0;
        stream.Seek(0, STREAM_SEEK_CUR, Some(&mut length))?;
        let length = usize::try_from(length).map_err(|_| ImageError::TooLarge)?;
        let block = GetHGlobalFromStream(&stream)?;
        let mut data = global::read(block, usize::MAX).ok_or(ImageError::Invalid)?;
        data.truncate(length);
        Ok(data)
    }
}

/// Prepends the file header a BMP decoder needs to a packed DIB.
fn dib_as_bmp(dib: &[u8]) -> Result<Vec<u8>, ImageError> {
    let u32_at = |at: usize| {
        dib.get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or(ImageError::Invalid)
    };
    let header = u32_at(0)? as usize;
    if header < DIB_HEADER || header > dib.len() {
        return Err(ImageError::Invalid);
    }
    let bits = u32_at(14)? & 0xFFFF;
    let compression = u32_at(16)?;
    let mut colors = u32_at(32)? as usize;
    if colors == 0 && bits <= 8 {
        colors = 1 << bits;
    }
    // Only the 40-byte header keeps its masks after the header:
    // BI_BITFIELDS has three, BI_ALPHABITFIELDS four.
    let masks = match compression {
        3 if header == DIB_HEADER => 12,
        6 if header == DIB_HEADER => 16,
        _ => 0,
    };
    // Above 8 bits the table is only a hint, but it still takes the space it says.
    if bits <= 8 {
        colors = colors.min(256);
    }
    let offset = colors
        .checked_mul(4)
        .and_then(|table| table.checked_add(FILE_HEADER + header + masks))
        .ok_or(ImageError::Invalid)?;
    let total = FILE_HEADER + dib.len();
    if offset > total {
        return Err(ImageError::Invalid);
    }
    let mut bmp = Vec::with_capacity(total);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(total as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}

/// A bottom-up 32-bit `CF_DIB` block.
fn pixels_to_dib(pixels: &Pixels) -> Vec<u8> {
    let stride = pixels.width as usize * 4;
    let mut dib = Vec::with_capacity(DIB_HEADER + pixels.bgra.len());
    for value in [DIB_HEADER as u32, pixels.width, pixels.height] {
        dib.extend_from_slice(&value.to_le_bytes());
    }
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&[0; 4]);
    dib.extend_from_slice(&(pixels.bgra.len() as u32).to_le_bytes());
    dib.extend_from_slice(&[0; 16]);
    for row in pixels.bgra.chunks_exact(stride.max(1)).rev() {
        dib.extend_from_slice(row);
    }
    dib
}

/// Re-encodes an image file (PNG, BMP, ...) as PNG.
pub fn to_png(image: &[u8]) -> Result<Vec<u8>, ImageError> {
    encode_png(&decode(image)?)
}

/// A small copy of an image.
pub struct Thumbnail {
    /// Width and height of the image itself.
    pub source: (u32, u32),
    pub width: u32,
    pub height: u32,
    /// Top-down RGBA pixels.
    pub rgba: Vec<u8>,
}

/// Shrinks an image (nearest pixel) so that neither side exceeds `max_side`.
pub fn thumbnail(image: &[u8], max_side: u32) -> Result<Thumbnail, ImageError> {
    let pixels = decode(image)?;
    let longest = pixels.width.max(pixels.height).max(1);
    let scale = |side: u32| {
        let shrunk = u64::from(side) * u64::from(max_side.min(longest)) / u64::from(longest);
        (shrunk as u32).max(1)
    };
    let (width, height) = (scale(pixels.width), scale(pixels.height));
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let row = u64::from(y) * u64::from(pixels.height) / u64::from(height);
        for x in 0..width {
            let column = u64::from(x) * u64::from(pixels.width) / u64::from(width);
            let at = (row * u64::from(pixels.width) + column) as usize * 4;
            if let Some([b, g, r, a]) = pixels.bgra.get(at..at + 4) {
                rgba.extend_from_slice(&[*r, *g, *b, *a]);
            }
        }
    }
    Ok(Thumbnail {
        source: (pixels.width, pixels.height),
        width,
        height,
        rgba,
    })
}

/// Converts an image file (PNG, BMP, ...) to a `CF_DIB` block.
pub fn to_dib(image: &[u8]) -> Result<Vec<u8>, ImageError> {
    Ok(pixels_to_dib(&decode(image)?))
}

pub fn dib_to_png(dib: &[u8]) -> Result<Vec<u8>, ImageError> {
    to_png(&dib_as_bmp(dib)?)
}

#[cfg(test)]
mod tests;
