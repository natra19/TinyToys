//! The kernel's adapter performance data: the fallback where there is no vendor library.
//! Of the values shown only the temperature comes in a usable unit.

use tt_core::perf::{Reading, Unavailable};
use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID,
    D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERPERFDATA,
};
use windows::Win32::Foundation::LUID;

use super::policy::Values;

pub(super) fn values(luid: u64) -> Values {
    let mut values = Values::missing(Unavailable::NotReported);
    values.temperature = temperature(luid);
    values
}

fn temperature(luid: u64) -> Reading<f32> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: LUID {
            LowPart: luid as u32,
            HighPart: (luid >> 32) as i32,
        },
        ..Default::default()
    };
    // SAFETY: a valid in/out struct.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.0 < 0 {
        return Err(Unavailable::Failed);
    }
    let mut data = D3DKMT_ADAPTER_PERFDATA::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_ADAPTERPERFDATA,
        pPrivateDriverData: (&raw mut data).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
    };
    // SAFETY: an open adapter; the data buffer is passed with its size.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    let close = D3DKMT_CLOSEADAPTER {
        hAdapter: open.hAdapter,
    };
    // SAFETY: the adapter opened above. Nothing to do on failure.
    let _ = unsafe { D3DKMTCloseAdapter(&close) };
    // Tenths of a degree; 0 means the driver does not report it.
    if status.0 < 0 || data.Temperature == 0 {
        return Err(Unavailable::NoGpuTemperature);
    }
    Ok(data.Temperature as f32 / 10.0)
}
