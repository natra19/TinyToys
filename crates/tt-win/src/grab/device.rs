//! The Direct3D 11 device of one capture and the way pixels come back from it.

use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows::core::Interface;

use super::GrabError;
use crate::frozen::pixels;

#[derive(Clone)]
pub(crate) struct Device {
    pub(crate) d3d: ID3D11Device,
    pub(crate) context: ID3D11DeviceContext,
}

impl Device {
    /// The graphics card, or the software renderer where there is none.
    pub(crate) fn new() -> Result<Self, GrabError> {
        Self::of(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::software())
    }

    pub(crate) fn software() -> Result<Self, GrabError> {
        Self::of(D3D_DRIVER_TYPE_WARP)
    }

    fn of(driver: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE) -> Result<Self, GrabError> {
        let (mut d3d, mut context) = (None, None);
        // SAFETY: valid out pointers; no adapter, software module or level list.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                Some(&mut context),
            )
        }?;
        let (Some(d3d), Some(context)) = (d3d, context) else {
            return Err(GrabError::DeviceLost);
        };
        // The capture's own thread uses the device while we copy from it.
        if let Ok(threads) = context.cast::<ID3D11Multithread>() {
            // SAFETY: no preconditions; the result is the previous setting.
            let _ = unsafe { threads.SetMultithreadProtected(true) };
        }
        Ok(Self { d3d, context })
    }

    /// The same device as WinRT wants it.
    pub(crate) fn winrt(&self) -> Result<IDirect3DDevice, GrabError> {
        let dxgi: IDXGIDevice = self.d3d.cast()?;
        // SAFETY: `dxgi` is a live device.
        let device = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?;
        Ok(device.cast()?)
    }

    pub(crate) fn lost(&self) -> bool {
        // SAFETY: no preconditions.
        unsafe { self.d3d.GetDeviceRemovedReason() }.is_err()
    }

    /// `error`, or `DeviceLost` when that is why it happened.
    pub(crate) fn explain(&self, error: GrabError) -> GrabError {
        if self.lost() {
            GrabError::DeviceLost
        } else {
            error
        }
    }

    /// `width` x `height` pixels of `texture` from `left`, `top`, rows without padding.
    pub(crate) fn read(
        &self,
        texture: &ID3D11Texture2D,
        (left, top): (u32, u32),
        width: u32,
        height: u32,
        bytes_per_pixel: usize,
    ) -> Result<Vec<u8>, GrabError> {
        let mut description = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a valid out pointer.
        unsafe { texture.GetDesc(&mut description) };
        let inside = |from: u32, size: u32, all: u32| {
            size > 0 && from.checked_add(size).is_some_and(|end| end <= all)
        };
        if !inside(left, width, description.Width) || !inside(top, height, description.Height) {
            return Err(GrabError::Empty);
        }
        description.Width = width;
        description.Height = height;
        description.MipLevels = 1;
        description.ArraySize = 1;
        description.Usage = D3D11_USAGE_STAGING;
        description.BindFlags = 0;
        description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        description.MiscFlags = 0;
        let mut staging = None;
        // SAFETY: the description is complete; a valid out pointer.
        unsafe {
            self.d3d
                .CreateTexture2D(&description, None, Some(&mut staging))
        }
        .map_err(|e| self.explain(e.into()))?;
        let staging = staging.ok_or(GrabError::Memory)?;
        let area = D3D11_BOX {
            left,
            top,
            front: 0,
            right: left + width,
            bottom: top + height,
            back: 1,
        };
        let row = width as usize * bytes_per_pixel;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures belong to this device and the box lies inside both. While
        // mapped, `pData` holds `height` rows of `RowPitch` bytes, the last at least `row`
        // long; it is not used after `Unmap`.
        unsafe {
            self.context
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, texture, 0, Some(&area));
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| self.explain(e.into()))?;
            let pitch = mapped.RowPitch as usize;
            let length = pitch * (height as usize - 1) + row;
            let padded = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), length);
            let rows = pixels::unpad(padded, pitch, row, height as usize);
            self.context.Unmap(&staging, 0);
            rows.ok_or(GrabError::Memory)
        }
    }
}
