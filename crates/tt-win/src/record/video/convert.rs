//! The Direct3D 11 step from captured pixels to NV12.

use tt_core::capture::record::clicks::{MAX_RINGS, RADIUS};
use tt_core::capture::record::plan::Sizes;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::*;

use crate::grab::GrabError;

mod plain;
mod setup;

pub(crate) use plain::Plain;

/// Turns the pixels of a frame into the bytes the file takes.
pub(crate) trait Render {
    /// `pixels` holds the crop, rows without padding. `rings` are places in it.
    fn convert(&mut self, pixels: &[u8], rings: &[(i32, i32)]) -> Result<Vec<u8>, GrabError>;
}

impl Render for Converter {
    fn convert(&mut self, pixels: &[u8], rings: &[(i32, i32)]) -> Result<Vec<u8>, GrabError> {
        Converter::convert(self, pixels, rings)
    }
}

/// What the captured pixels are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Input {
    Bgra8,
    /// scRGB half floats, with the SDR white level.
    Float16 {
        sdr_white: f32,
    },
}

impl Input {
    pub(crate) fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Bgra8 => 4,
            Self::Float16 { .. } => 8,
        }
    }
}

/// The values of the shaders' constant buffer.
#[repr(C)]
#[derive(Default)]
struct Constants {
    source_size: [f32; 2],
    video_size: [f32; 2],
    white: f32,
    ring_count: f32,
    ring_radius: f32,
    padding: f32,
    rings: [[f32; 4]; MAX_RINGS],
}

/// One render target and the copy of it that memory can read.
struct Plane {
    target: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    width: u32,
    height: u32,
    shader: ID3D11PixelShader,
    /// Bytes in one row.
    row: usize,
}

pub(crate) struct Converter {
    context: ID3D11DeviceContext,
    source: ID3D11Texture2D,
    source_view: ID3D11ShaderResourceView,
    vertex: ID3D11VertexShader,
    sampler: ID3D11SamplerState,
    constants: ID3D11Buffer,
    planes: [Plane; 2],
    input: Input,
    sizes: Sizes,
}

impl Converter {
    /// Size of one NV12 picture.
    pub(crate) fn length(&self) -> usize {
        let (width, height) = self.sizes.video;
        width as usize * height as usize * 3 / 2
    }

    /// `pixels` holds the crop, rows without padding. `rings` are places in it. The result is
    /// NV12 without padding.
    pub(crate) fn convert(
        &mut self,
        pixels: &[u8],
        rings: &[(i32, i32)],
    ) -> Result<Vec<u8>, GrabError> {
        let (width, height) = self.sizes.crop;
        let pitch = width as usize * self.input.bytes_per_pixel();
        if pixels.len() != pitch * height as usize {
            return Err(GrabError::Empty);
        }
        let constants = self.constants(rings);
        let mut picture = Vec::new();
        picture
            .try_reserve_exact(self.length())
            .map_err(|_| GrabError::Memory)?;
        let context = &self.context;
        // SAFETY: the source texture is `crop` large and `pixels` holds that many rows of
        // `pitch` bytes (checked above). The constant buffer is as large as
        // `Constants`. All objects belong to this context's device.
        unsafe {
            context.UpdateSubresource(
                &self.source,
                0,
                None,
                pixels.as_ptr().cast(),
                pitch as u32,
                0,
            );
            context.UpdateSubresource(
                &self.constants,
                0,
                None,
                (&raw const constants).cast(),
                0,
                0,
            );
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.vertex, None);
            context.PSSetShaderResources(0, Some(&[Some(self.source_view.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
        }
        for plane in &self.planes {
            self.draw(plane, &mut picture)?;
        }
        Ok(picture)
    }

    fn constants(&self, rings: &[(i32, i32)]) -> Constants {
        let pair = |(w, h): (u32, u32)| [w as f32, h as f32];
        let mut constants = Constants {
            source_size: pair(self.sizes.crop),
            video_size: pair(self.sizes.video),
            white: match self.input {
                Input::Bgra8 => 0.0,
                Input::Float16 { sdr_white } if sdr_white > 0.0 => sdr_white,
                Input::Float16 { .. } => 1.0,
            },
            ring_count: rings.len().min(MAX_RINGS) as f32,
            ring_radius: RADIUS,
            ..Default::default()
        };
        for (slot, &(x, y)) in constants.rings.iter_mut().zip(rings) {
            *slot = [x as f32, y as f32, 0.0, 0.0];
        }
        constants
    }

    fn draw(&self, plane: &Plane, into: &mut Vec<u8>) -> Result<(), GrabError> {
        let context = &self.context;
        let viewport = D3D11_VIEWPORT {
            Width: plane.width as f32,
            Height: plane.height as f32,
            MaxDepth: 1.0,
            ..Default::default()
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the objects belong to this device; the staging texture has the size and
        // format of the target. While mapped, `pData` holds `height` rows of `RowPitch` bytes,
        // each at least `row` long; nothing is used after `Unmap`.
        unsafe {
            context.OMSetRenderTargets(Some(&[Some(plane.view.clone())]), None);
            context.RSSetViewports(Some(&[viewport]));
            context.PSSetShader(&plane.shader, None);
            context.Draw(3, 0);
            context.CopyResource(&plane.staging, &plane.target);
            context.Map(&plane.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            let data = mapped.pData.cast::<u8>().cast_const();
            for y in 0..plane.height as usize {
                let row = data.add(y * mapped.RowPitch as usize);
                into.extend_from_slice(std::slice::from_raw_parts(row, plane.row));
            }
            context.Unmap(&plane.staging, 0);
        }
        Ok(())
    }
}
