//! Stops an event tracing session by its name.

use windows::Win32::System::Diagnostics::Etw::{
    CONTROLTRACE_HANDLE, ControlTraceW, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_PROPERTIES,
    WNODE_FLAG_TRACED_GUID,
};
use windows::core::{HSTRING, PCWSTR};

/// The properties block with the room Windows writes the names into.
#[repr(C)]
#[derive(Default)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    logger_name: NameBuffer,
    log_file_name: NameBuffer,
}

/// 1024 characters, the documented maximum of a session or log file name.
#[repr(C)]
struct NameBuffer([u16; 1024]);

impl Default for NameBuffer {
    fn default() -> Self {
        Self([0; 1024])
    }
}

/// Does nothing if there is no such session or it may not be controlled.
pub(super) fn stop(name: &str) {
    let name = HSTRING::from(name);
    let mut properties = Box::<Properties>::default();
    properties.head.Wnode.BufferSize = size_of::<Properties>() as u32;
    properties.head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    properties.head.LoggerNameOffset = std::mem::offset_of!(Properties, logger_name) as u32;
    properties.head.LogFileNameOffset = std::mem::offset_of!(Properties, log_file_name) as u32;
    // SAFETY: the block is as large as `BufferSize` says and the offsets lie inside it.
    let status = unsafe {
        ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name.as_ptr()),
            &mut properties.head,
            EVENT_TRACE_CONTROL_STOP,
        )
    };
    tracing::debug!(code = status.0, "trace session stop");
}
