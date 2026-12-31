//! Finds actions that ask for the same hotkey.

use super::{HotkeyBinding, ModuleId};
use crate::Hotkey;

/// One action of one module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionRef {
    pub module: ModuleId,
    pub action: &'static str,
    pub label: &'static str,
}

/// A hotkey wanted by two or more actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotkeyConflict {
    pub hotkey: Hotkey,
    pub actions: Vec<ActionRef>,
}

/// Compares the preferred hotkeys of the enabled modules. Results keep the order of the input.
pub fn find_conflicts(bindings: &[(ModuleId, Vec<HotkeyBinding>)]) -> Vec<HotkeyConflict> {
    let mut wanted: Vec<HotkeyConflict> = Vec::new();
    for (module, module_bindings) in bindings {
        for binding in module_bindings {
            let Some(hotkey) = binding.preferred else {
                continue;
            };
            let action = ActionRef {
                module: *module,
                action: binding.action,
                label: binding.label,
            };
            match wanted.iter_mut().find(|entry| entry.hotkey == hotkey) {
                Some(entry) => entry.actions.push(action),
                None => wanted.push(HotkeyConflict {
                    hotkey,
                    actions: vec![action],
                }),
            }
        }
    }
    wanted.retain(|entry| entry.actions.len() > 1);
    wanted
}
