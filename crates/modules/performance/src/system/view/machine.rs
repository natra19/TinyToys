//! Windows, the processor, the board and the memory.

use tt_core::perf::Reading;
use tt_core::perf::system::*;

use super::{Group, on_off};
use crate::format::{bytes, gigahertz};
use crate::system::names;

pub(super) fn windows(info: &WindowsInfo) -> Group {
    let WindowsInfo {
        edition,
        version,
        build,
        activation,
        tpm,
        secure_boot,
        installed,
        uptime_seconds,
        device_name,
        architecture,
        language,
    } = info;
    let mut group = Group::default();
    group.copied("Edition", edition.clone());
    group.copied("Version", version.clone());
    group.copied("Build", build.clone());
    group.copied("Architecture", architecture.clone());
    group.copied("Display language", language.clone());
    group.copied("Installed", installed.clone());
    group.copied("Up for", uptime_seconds.map(up_for));
    group.shown("Device name", device_name.clone());
    let activation = activation.map(|state| match state {
        Activation::Genuine => "Genuine".to_owned(),
        Activation::NotGenuine => "Not genuine".to_owned(),
    });
    group.copied("Activation", activation);
    let tpm = tpm.clone().map(|tpm| match tpm {
        Tpm::Version(version) => version,
        Tpm::NotPresent => "Not present".to_owned(),
    });
    group.copied("TPM version", tpm);
    group.copied("Secure Boot", secure_boot.map(|on| on_off(on).to_owned()));
    group
}

/// The two largest units: `3 days, 4 hours`.
fn up_for(seconds: u64) -> String {
    let count = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3_600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("{}, {}", count(days, "day"), count(hours, "hour"))
    } else if hours > 0 {
        format!("{}, {}", count(hours, "hour"), count(minutes, "minute"))
    } else {
        count(minutes, "minute")
    }
}

pub(super) fn processor(info: &ProcessorInfo) -> Group {
    let ProcessorInfo {
        name,
        cores,
        logical_processors,
        base_clock_mhz,
        architecture,
        signature,
        caches,
        hybrid,
        instruction_sets,
        virtualization,
    } = info;
    let mut group = Group::default();
    group.copied(
        "Name",
        name.as_ref().map(|n| names::device(n)).map_err(|&e| e),
    );
    group.copied("Cores", cores.map(|n| n.to_string()));
    if let Some(HybridCores {
        performance,
        efficiency,
    }) = hybrid
    {
        group.copied("Performance cores", Ok(performance.to_string()));
        group.copied("Efficiency cores", Ok(efficiency.to_string()));
    }
    group.copied("Threads", logical_processors.map(|n| n.to_string()));
    group.copied("Base clock", base_clock_mhz.map(gigahertz));
    match caches {
        Ok(Caches { l1, l2, l3 }) => {
            for (label, size) in [("L1 cache", l1), ("L2 cache", l2), ("L3 cache", l3)] {
                if *size > 0 {
                    group.copied(label, Ok(bytes(*size)));
                }
            }
        }
        Err(reason) => group.copied("Cache", Err(*reason)),
    }
    group.copied("Architecture", architecture.clone());
    group.copied("Identification", signature.clone());
    if !instruction_sets.is_empty() {
        group.copied("Instruction sets", Ok(instruction_sets.join(", ")));
    }
    group.copied(
        "Virtualisation",
        virtualization.map(|on| on_off(on).to_owned()),
    );
    group
}

pub(super) fn motherboard(info: &MotherboardInfo) -> Vec<Group> {
    let MotherboardInfo {
        maker,
        model,
        bios_version,
        bios_date,
        board_version,
        bios_maker,
        bios_mode,
        pc_maker,
        pc_model,
    } = info;
    let titled = |title: &str| Group::titled(Some(title.to_owned()));
    let mut pc = titled("PC");
    pc.copied("Maker", pc_maker.clone());
    pc.copied("Model", pc_model.clone());
    let mut board = titled("Board");
    board.copied("Maker", maker.clone());
    board.copied("Model", model.clone());
    board.copied("Version", board_version.clone());
    let mut bios = titled("BIOS");
    bios.copied("Maker", bios_maker.clone());
    bios.copied("Version", bios_version.clone());
    bios.copied("Date", bios_date.clone());
    bios.copied("Mode", bios_mode.clone());
    vec![pc, board, bios]
}

pub(super) fn memory(info: &MemoryInfo) -> Vec<Group> {
    let MemoryInfo {
        total,
        usable,
        slots,
        free_slots,
    } = info;
    let mut first = Group::default();
    first.copied("Total", total.map(bytes));
    first.copied("Usable by Windows", usable.map(bytes));
    let mut groups = Vec::new();
    match slots {
        Ok(slots) => {
            let all = free_slots.map(|free| slots.len() + free as usize);
            first.copied(
                "Slots used",
                all.map(|all| format!("{} of {all}", slots.len())),
            );
            for (index, slot) in slots.iter().enumerate() {
                let mut group = Group::titled(Some(format!("Slot {}", index + 1)));
                memory_slot(slot, &mut group);
                groups.push(group);
            }
        }
        Err(reason) => first.copied("Slots", Err(*reason)),
    }
    first.copied("Empty slots", free_slots.map(|n| n.to_string()));
    groups.insert(0, first);
    groups
}

fn memory_slot(slot: &MemorySlot, group: &mut Group) {
    let MemorySlot {
        size,
        kind,
        speed_mts,
        rated_mts,
        maker,
        part_number,
        form_factor,
    } = slot;
    let mts = |speed: &Reading<u32>| speed.map(|speed| format!("{speed} MT/s"));
    group.copied("Size", size.map(bytes));
    group.copied("Type", kind.clone());
    group.copied("Speed", mts(speed_mts));
    group.copied("Rated speed", mts(rated_mts));
    group.copied("Form factor", form_factor.clone());
    group.copied("Maker", maker.clone());
    group.copied("Part number", part_number.clone());
}
