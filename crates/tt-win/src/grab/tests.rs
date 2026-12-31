use tt_core::capture::{Point, Rect};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::w;

use super::colour::white_scale;
use super::device::Device;
use super::window_list::{Facts, listed, listed_minimized};
use super::{
    FrameSource, GrabError, PixelFormat, Source, monitor, monitor_colour, region, windows,
};

fn shown() -> Facts {
    Facts {
        visible: true,
        class: "Notepad".into(),
        ..Facts::default()
    }
}

#[test]
fn only_windows_a_click_can_mean_are_listed() {
    assert!(listed(&shown()));
    let tool = Facts {
        ex_style: WS_EX_TOOLWINDOW.0,
        ..shown()
    };
    assert!(listed(&tool), "tool windows are on screen and stay");
    let translucent = Facts {
        ex_style: WS_EX_LAYERED.0,
        alpha: Some(128),
        ..shown()
    };
    assert!(listed(&translucent));
    let left_out = [
        Facts {
            visible: false,
            ..shown()
        },
        Facts {
            minimized: true,
            ..shown()
        },
        Facts {
            cloaked: true,
            ..shown()
        },
        Facts {
            own: true,
            ..shown()
        },
        Facts {
            ex_style: WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0,
            ..shown()
        },
        Facts {
            ex_style: WS_EX_LAYERED.0,
            alpha: Some(0),
            ..shown()
        },
        Facts {
            class: "Progman".into(),
            ..shown()
        },
        Facts {
            class: "WorkerW".into(),
            ..shown()
        },
    ];
    for facts in left_out {
        assert!(!listed(&facts), "{facts:?}");
    }
}

#[test]
fn minimized_windows_keep_the_same_exclusions_and_skip_tool_windows() {
    let min = Facts {
        minimized: true,
        ..shown()
    };
    assert!(listed_minimized(&min));
    assert!(!listed_minimized(&shown()));
    for excluded in [
        Facts {
            visible: false,
            ..min.clone()
        },
        Facts {
            cloaked: true,
            ..min.clone()
        },
        Facts {
            own: true,
            ..min.clone()
        },
        Facts {
            ex_style: WS_EX_TOOLWINDOW.0,
            ..min.clone()
        },
        Facts {
            ex_style: WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0,
            ..min.clone()
        },
        Facts {
            ex_style: WS_EX_LAYERED.0,
            alpha: Some(0),
            ..min.clone()
        },
        Facts {
            class: "Progman".into(),
            ..min.clone()
        },
    ] {
        assert!(!listed_minimized(&excluded), "{excluded:?}");
    }
}

#[test]
fn a_hidden_window_of_ours_is_not_in_the_list() {
    // SAFETY: a system class; the window is never shown and is destroyed below.
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            10,
            10,
            None,
            None,
            None,
            None,
        )
    }
    .expect("a hidden window");
    let list = windows().expect("enumerating needs no desktop");
    // SAFETY: created above on this thread.
    unsafe { DestroyWindow(window) }.expect("our window");
    assert!(list.iter().all(|w| w.pid != std::process::id()));
    assert!(
        list.iter()
            .all(|w| w.bounds.width > 0 && w.bounds.height > 0)
    );
}

#[test]
fn a_window_that_is_gone_is_refused_before_any_capture() {
    for format in [PixelFormat::Bgra8, PixelFormat::Float16] {
        let result = FrameSource::start(Source::Window(0), format, false);
        assert!(matches!(
            result.map(|_| ()),
            Err(GrabError::NotCapturable | GrabError::Unsupported)
        ));
    }
}

#[test]
fn places_on_no_monitor_are_refused() {
    let nowhere = Point {
        x: 2_000_000,
        y: -2_000_000,
    };
    let area = Rect {
        origin: nowhere,
        width: 10,
        height: 10,
    };
    let refused = |e: &GrabError| matches!(e, GrabError::Empty | GrabError::NoMonitor);
    assert!(region(area).is_err_and(|e| refused(&e)));
    assert!(monitor(nowhere).is_err_and(|e| refused(&e)));
    assert!(monitor_colour(nowhere).is_err_and(|e| refused(&e)));
}

#[test]
fn the_white_level_is_a_thousandth_of_80_nits() {
    assert_eq!(white_scale(Some(1000)), 1.0);
    assert_eq!(white_scale(Some(2500)), 2.5);
    assert_eq!(white_scale(Some(0)), 1.0);
    assert_eq!(white_scale(None), 1.0);
}

fn texture(device: &Device, format: DXGI_FORMAT, bpp: u32, data: &[u8]) -> ID3D11Texture2D {
    let description = D3D11_TEXTURE2D_DESC {
        Width: 5,
        Height: 3,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    assert_eq!(data.len(), (5 * 3 * bpp) as usize);
    let initial = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr().cast(),
        SysMemPitch: 5 * bpp,
        SysMemSlicePitch: 0,
    };
    let mut texture = None;
    // SAFETY: `initial` points at `data`, which holds 3 rows of the given pitch.
    unsafe {
        device
            .d3d
            .CreateTexture2D(&description, Some(&initial), Some(&mut texture))
    }
    .expect("a small texture");
    texture.expect("a texture")
}

#[test]
fn a_part_of_a_texture_is_read_back_without_padding() {
    let device = Device::software().expect("WARP is part of Windows");
    for (format, bpp) in [
        (DXGI_FORMAT_B8G8R8A8_UNORM, 4_u32),
        (DXGI_FORMAT_R16G16B16A16_FLOAT, 8),
    ] {
        let data: Vec<u8> = (0..5 * 3 * bpp).map(|i| i as u8).collect();
        let texture = texture(&device, format, bpp, &data);
        let read = device
            .read(&texture, (0, 0), 3, 2, bpp as usize)
            .expect("inside the texture");
        let row = (5 * bpp) as usize;
        let part = (3 * bpp) as usize;
        let expected = [&data[..part], &data[row..row + part]].concat();
        assert_eq!(read, expected);
        assert!(device.read(&texture, (0, 0), 6, 1, bpp as usize).is_err());
        assert!(device.read(&texture, (0, 0), 0, 1, bpp as usize).is_err());
        // Columns 2..4 of rows 1..3.
        let part = device
            .read(&texture, (2, 1), 2, 2, bpp as usize)
            .expect("inside the texture");
        let from = (2 * bpp) as usize;
        let cut = |r: usize| &data[r * row + from..r * row + from + (2 * bpp) as usize];
        assert_eq!(part, [cut(1), cut(2)].concat());
        assert!(device.read(&texture, (4, 0), 2, 1, bpp as usize).is_err());
        assert!(device.read(&texture, (0, 2), 1, 2, bpp as usize).is_err());
    }
}

#[test]
fn a_capture_device_is_usable_by_winrt() {
    let device = Device::new().expect("a device");
    assert!(!device.lost());
    device.winrt().expect("the WinRT wrapper");
}
