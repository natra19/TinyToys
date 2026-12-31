//! Name, core counts, clock, caches and features of the processor.

use tt_core::perf::system::{Caches, HybridCores, ProcessorInfo};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::SystemInformation::{
    GetLogicalProcessorInformationEx, GetNativeSystemInfo, PROCESSOR_ARCHITECTURE_AMD64,
    PROCESSOR_ARCHITECTURE_ARM64, PROCESSOR_ARCHITECTURE_INTEL, RelationCache,
    RelationProcessorCore, SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};
use windows::Win32::System::Threading::{IsProcessorFeaturePresent, PF_VIRT_FIRMWARE_ENABLED};

use super::hklm;

const KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
/// `GroupCount` and the first `GroupMask` of a core record.
pub(crate) const GROUP_COUNT: usize = 30;
pub(crate) const MASKS: usize = 32;
/// A `GROUP_AFFINITY`: the mask, the group and three reserved words.
pub(crate) const AFFINITY: usize = size_of::<usize>() + 8;
/// `EfficiencyClass` of a core record.
const CLASS: usize = 9;

pub(super) fn read() -> ProcessorInfo {
    let records = core_records();
    let counts = records
        .as_ref()
        .map_err(|&e| e)
        .and_then(|b| counts(b).ok_or(Unavailable::Failed));
    ProcessorInfo {
        name: hklm::string(KEY, "ProcessorNameString"),
        cores: counts.map(|c| c.0),
        logical_processors: counts.map(|c| c.1),
        base_clock_mhz: hklm::dword(KEY, "~MHz"),
        architecture: architecture(),
        signature: hklm::string(KEY, "Identifier").and_then(|text| signature(&text)),
        caches: cache_records().and_then(|b| caches(&b).ok_or(Unavailable::Failed)),
        hybrid: records.ok().and_then(|b| hybrid(&b)),
        instruction_sets: instruction_sets(),
        virtualization: Ok(virtualization()),
    }
}

/// The architecture of the processor, also under emulation.
pub(super) fn architecture() -> Reading<String> {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: a valid out pointer.
    unsafe { GetNativeSystemInfo(&mut info) };
    // SAFETY: the union always holds this pair of words.
    let kind = unsafe { info.Anonymous.Anonymous.wProcessorArchitecture };
    let name = match kind {
        PROCESSOR_ARCHITECTURE_AMD64 => "64-bit (x64)",
        PROCESSOR_ARCHITECTURE_ARM64 => "64-bit (ARM)",
        PROCESSOR_ARCHITECTURE_INTEL => "32-bit (x86)",
        _ => return Err(Unavailable::NotReported),
    };
    Ok(name.to_owned())
}

/// `Intel64 Family 6 Model 154 Stepping 3` as `Family 6, model 154, stepping 3`.
fn signature(identifier: &str) -> Reading<String> {
    let words: Vec<&str> = identifier.split_whitespace().collect();
    let number = |name: &str| {
        let at = words.iter().position(|w| w.eq_ignore_ascii_case(name))?;
        words.get(at + 1)?.parse::<u32>().ok()
    };
    match (number("Family"), number("Model"), number("Stepping")) {
        (Some(family), Some(model), Some(stepping)) => Ok(format!(
            "Family {family}, model {model}, stepping {stepping}"
        )),
        _ => Err(Unavailable::NotReported),
    }
}

/// Firmware virtualisation is on. Under a hypervisor Windows no longer reports the firmware
/// switch, but the hypervisor could not run without it.
fn virtualization() -> bool {
    // SAFETY: a constant of the API.
    under_hypervisor() || unsafe { IsProcessorFeaturePresent(PF_VIRT_FIRMWARE_ENABLED) }.as_bool()
}

/// The "hypervisor present" bit of `cpuid` leaf 1.
#[cfg(target_arch = "x86_64")]
fn under_hypervisor() -> bool {
    std::arch::x86_64::__cpuid(1).ecx & (1 << 31) != 0
}

#[cfg(not(target_arch = "x86_64"))]
fn under_hypervisor() -> bool {
    false
}

#[cfg(target_arch = "x86_64")]
fn instruction_sets() -> Vec<String> {
    use std::arch::is_x86_feature_detected as has;
    [
        ("SSE4.2", has!("sse4.2")),
        ("AES", has!("aes")),
        ("SHA", has!("sha")),
        ("AVX", has!("avx")),
        ("AVX2", has!("avx2")),
        ("FMA3", has!("fma")),
        ("AVX-512", has!("avx512f")),
    ]
    .into_iter()
    .filter(|&(_, present)| present)
    .map(|(name, _)| name.to_owned())
    .collect()
}

#[cfg(not(target_arch = "x86_64"))]
fn instruction_sets() -> Vec<String> {
    Vec::new()
}

pub(crate) fn core_records() -> Reading<Vec<u8>> {
    records(RelationProcessorCore)
}

fn cache_records() -> Reading<Vec<u8>> {
    records(RelationCache)
}

fn records(
    relation: windows::Win32::System::SystemInformation::LOGICAL_PROCESSOR_RELATIONSHIP,
) -> Reading<Vec<u8>> {
    let mut length = 0u32;
    // SAFETY: a size query; it fails with the needed length.
    let _ = unsafe { GetLogicalProcessorInformationEx(relation, None, &mut length) };
    let mut buffer = vec![0u8; length as usize];
    // SAFETY: the buffer holds `length` bytes; Windows writes the records unaligned-safe bytes.
    unsafe {
        GetLogicalProcessorInformationEx(
            relation,
            Some(
                buffer
                    .as_mut_ptr()
                    .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            ),
            &mut length,
        )
    }
    .map_err(|_| Unavailable::Failed)?;
    buffer.truncate(length as usize);
    Ok(buffer)
}

/// The variable-length records; `None` in place of a cut one.
fn each(mut records: &[u8]) -> impl Iterator<Item = Option<&[u8]>> {
    std::iter::from_fn(move || {
        if records.is_empty() {
            return None;
        }
        let size = records
            .get(4..8)
            .and_then(|b| b.try_into().ok())
            .map(|b| u32::from_le_bytes(b) as usize);
        let record = size.filter(|&s| s >= 8).and_then(|s| records.get(..s));
        records = record.map_or(&[], |r| &records[r.len()..]);
        Some(record)
    })
}

/// `CACHE_RELATIONSHIP`: the level at 8 and the size at 12.
fn caches(records: &[u8]) -> Option<Caches> {
    let mut total = Caches {
        l1: 0,
        l2: 0,
        l3: 0,
    };
    for record in each(records) {
        let record = record?;
        let level = *record.get(8)?;
        let size = u64::from(u32::from_le_bytes(record.get(12..16)?.try_into().ok()?));
        match level {
            1 => total.l1 += size,
            2 => total.l2 += size,
            3 => total.l3 += size,
            _ => {}
        }
    }
    (total.l1 > 0).then_some(total)
}

/// Performance and efficiency cores, where the cores have two or more classes: the highest
/// class is the performance one.
fn hybrid(records: &[u8]) -> Option<HybridCores> {
    let classes: Vec<u8> = each(records)
        .map(|record| record.and_then(|r| r.get(CLASS).copied()))
        .collect::<Option<_>>()?;
    let top = *classes.iter().max()?;
    let performance = classes.iter().filter(|&&c| c == top).count();
    let efficiency = classes.len() - performance;
    (efficiency > 0).then_some(HybridCores {
        performance: performance as u32,
        efficiency: efficiency as u32,
    })
}

/// Cores and logical processors from the core records; `None` if a record is cut or malformed.
fn counts(mut records: &[u8]) -> Option<(u32, u32)> {
    let (mut cores, mut logical) = (0u32, 0u32);
    while !records.is_empty() {
        let size = u32::from_le_bytes(records.get(4..8)?.try_into().ok()?) as usize;
        let record = records.get(..size).filter(|r| r.len() >= MASKS)?;
        let groups = u16::from_le_bytes(record.get(GROUP_COUNT..MASKS)?.try_into().ok()?);
        for group in 0..usize::from(groups) {
            let at = MASKS + group * AFFINITY;
            let mask = record.get(at..at + size_of::<usize>())?;
            logical += mask.iter().map(|b| b.count_ones()).sum::<u32>();
        }
        cores += 1;
        records = &records[size..];
    }
    (cores > 0).then_some((cores, logical))
}

#[cfg(test)]
mod tests;
