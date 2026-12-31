//! The real vendor queries: NVML for NVIDIA, the kernel's data for the rest.

use super::d3dkmt;
use super::nvml::Nvml;
use super::policy::{Target, Values, Vendor};
use crate::perf::slot::Slot;

#[derive(Default)]
pub(super) struct Drivers {
    nvml: Slot<Nvml>,
    pub(super) held: bool,
}

impl Drivers {
    pub(super) fn retry(&mut self) {
        self.nvml.retry();
    }
}

impl Vendor for Drivers {
    fn held(&self) -> bool {
        self.held
    }

    fn query(&mut self, target: &Target, nvml: bool) -> Values {
        if let (true, true, Some(pci)) = (nvml, target.nvidia, target.pci)
            && let Ok(library) = self.nvml.get_or_open("nvml", Nvml::open)
            && let Some(values) = library.values(pci)
        {
            return values;
        }
        // `poll` only queries adapters with a LUID.
        d3dkmt::values(target.id())
    }

    fn shut_down_nvml(&mut self) {
        // A failed load stays failed until a retry.
        if matches!(self.nvml, Slot::Open(_)) {
            self.nvml = Slot::Closed;
        }
    }
}
