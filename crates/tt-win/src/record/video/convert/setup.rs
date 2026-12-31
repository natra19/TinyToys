//! Creating the device, shaders and textures of a [`Converter`].

use tt_core::capture::record::plan::Sizes;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{PCSTR, s};

use super::{Constants, Converter, Input, Plane};
use crate::grab::GrabError;

const SHADERS: &str = include_str!("../convert.hlsl");

fn device(driver: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext), GrabError> {
    let (mut device, mut context) = (None, None);
    // SAFETY: valid out pointers; no adapter, software module or level list.
    unsafe {
        D3D11CreateDevice(
            None,
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG(0),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }?;
    device.zip(context).ok_or(GrabError::DeviceLost)
}

fn compile(entry: PCSTR, target: PCSTR) -> Result<Vec<u8>, GrabError> {
    let mut code = None;
    // SAFETY: the source pointer and length describe `SHADERS`; the names are terminated
    // constants; a valid out pointer.
    unsafe {
        D3DCompile(
            SHADERS.as_ptr().cast(),
            SHADERS.len(),
            None,
            None,
            None,
            entry,
            target,
            0,
            0,
            &mut code,
            None,
        )
    }?;
    let code = code.ok_or(GrabError::Memory)?;
    // SAFETY: the blob owns `GetBufferSize` bytes at `GetBufferPointer` while it lives.
    let bytes = unsafe {
        std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize())
    };
    Ok(bytes.to_vec())
}

fn texture(
    device: &ID3D11Device,
    (width, height): (u32, u32),
    format: DXGI_FORMAT,
    usage: D3D11_USAGE,
    bind: u32,
    access: u32,
) -> Result<ID3D11Texture2D, GrabError> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: usage,
        BindFlags: bind,
        CPUAccessFlags: access,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: a complete description and a valid out pointer.
    unsafe { device.CreateTexture2D(&description, None, Some(&mut texture)) }?;
    texture.ok_or(GrabError::Memory)
}

fn plane(
    device: &ID3D11Device,
    size: (u32, u32),
    format: DXGI_FORMAT,
    bytes_per_pixel: usize,
    entry: PCSTR,
) -> Result<Plane, GrabError> {
    let target = texture(
        device,
        size,
        format,
        D3D11_USAGE_DEFAULT,
        D3D11_BIND_RENDER_TARGET.0 as u32,
        0,
    )?;
    let staging = texture(
        device,
        size,
        format,
        D3D11_USAGE_STAGING,
        0,
        D3D11_CPU_ACCESS_READ.0 as u32,
    )?;
    let code = compile(entry, s!("ps_4_0"))?;
    let (mut view, mut shader) = (None, None);
    // SAFETY: a live texture of this device, compiled code and valid out pointers.
    unsafe {
        device.CreateRenderTargetView(&target, None, Some(&mut view))?;
        device.CreatePixelShader(&code, None, Some(&mut shader))?;
    }
    Ok(Plane {
        target,
        view: view.ok_or(GrabError::Memory)?,
        staging,
        width: size.0,
        height: size.1,
        shader: shader.ok_or(GrabError::Memory)?,
        row: size.0 as usize * bytes_per_pixel,
    })
}

impl Converter {
    /// On the graphics card, or in software where there is none.
    pub(crate) fn new(input: Input, sizes: Sizes) -> Result<Self, GrabError> {
        Self::on(D3D_DRIVER_TYPE_HARDWARE, input, sizes).or_else(|_| Self::software(input, sizes))
    }

    pub(crate) fn software(input: Input, sizes: Sizes) -> Result<Self, GrabError> {
        Self::on(D3D_DRIVER_TYPE_WARP, input, sizes)
    }

    fn on(driver: D3D_DRIVER_TYPE, input: Input, sizes: Sizes) -> Result<Self, GrabError> {
        let (device, context) = device(driver)?;
        let format = match input {
            Input::Bgra8 => DXGI_FORMAT_B8G8R8A8_UNORM,
            Input::Float16 { .. } => DXGI_FORMAT_R16G16B16A16_FLOAT,
        };
        let source = texture(
            &device,
            sizes.crop,
            format,
            D3D11_USAGE_DEFAULT,
            D3D11_BIND_SHADER_RESOURCE.0 as u32,
            0,
        )?;
        let (width, height) = sizes.video;
        let planes = [
            plane(&device, sizes.video, DXGI_FORMAT_R8_UNORM, 1, s!("luma"))?,
            plane(
                &device,
                (width / 2, height / 2),
                DXGI_FORMAT_R8G8_UNORM,
                2,
                s!("chroma"),
            )?,
        ];
        let sampling = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ..Default::default()
        };
        let buffer = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Constants>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        let code = compile(s!("vertex"), s!("vs_4_0"))?;
        let (mut source_view, mut vertex, mut sampler, mut constants) = (None, None, None, None);
        // SAFETY: complete descriptions, compiled code and valid out pointers.
        unsafe {
            device.CreateShaderResourceView(&source, None, Some(&mut source_view))?;
            device.CreateVertexShader(&code, None, Some(&mut vertex))?;
            device.CreateSamplerState(&sampling, Some(&mut sampler))?;
            device.CreateBuffer(&buffer, None, Some(&mut constants))?;
        }
        Ok(Self {
            context,
            source,
            source_view: source_view.ok_or(GrabError::Memory)?,
            vertex: vertex.ok_or(GrabError::Memory)?,
            sampler: sampler.ok_or(GrabError::Memory)?,
            constants: constants.ok_or(GrabError::Memory)?,
            planes,
            input,
            sizes,
        })
    }
}
