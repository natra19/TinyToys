//! Windows UI Automation backend for [`crate::app_tabs`].
//!
//! All COM objects are created on the caller's throwaway MTA worker thread and dropped
//! before `CoUninitialize`. No UIA event handlers are registered and no tab titles are
//! ever written to logs or errors.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows::Win32::Foundation::{
    HWND, LPARAM, LRESULT, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetDim, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_I4};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationLegacyIAccessiblePattern, IUIAutomationSelectionItemPattern,
    IUIAutomationTreeWalker, TreeScope_Children, TreeScope_Element, UIA_ControlTypePropertyId,
    UIA_DataGridControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_LegacyIAccessiblePatternId, UIA_ListControlTypeId, UIA_MenuBarControlTypeId,
    UIA_MenuControlTypeId, UIA_NamePropertyId, UIA_RuntimeIdPropertyId,
    UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId, UIA_StatusBarControlTypeId,
    UIA_TabControlTypeId, UIA_TabItemControlTypeId, UIA_TableControlTypeId,
    UIA_ToolBarControlTypeId, UIA_TreeControlTypeId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetWindowThreadProcessId, IsWindow, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_NULL,
};
use windows::core::{BSTR, Interface, PCWSTR, PWSTR};

use super::logic::{self, RawTab, TabTree};
use super::{CancelToken, HUNG_CHECK_MS, Tab, Tabs};
use crate::handle::{OwnedHandle, hwnd, wide};

const WINDOWS_11_BUILD: u32 = 22_000;
const UIA_CONN_TIMEOUT_MS: u32 = 150;
const UIA_TX_TIMEOUT_MS: u32 = 200;

const _: () = {
    assert!(logic::CT_EDIT == UIA_EditControlTypeId.0);
    assert!(logic::CT_LIST == UIA_ListControlTypeId.0);
    assert!(logic::CT_MENU == UIA_MenuControlTypeId.0);
    assert!(logic::CT_MENU_BAR == UIA_MenuBarControlTypeId.0);
    assert!(logic::CT_STATUS_BAR == UIA_StatusBarControlTypeId.0);
    assert!(logic::CT_TAB == UIA_TabControlTypeId.0);
    assert!(logic::CT_TAB_ITEM == UIA_TabItemControlTypeId.0);
    assert!(logic::CT_TOOL_BAR == UIA_ToolBarControlTypeId.0);
    assert!(logic::CT_TREE == UIA_TreeControlTypeId.0);
    assert!(logic::CT_DATA_GRID == UIA_DataGridControlTypeId.0);
    assert!(logic::CT_DOCUMENT == UIA_DocumentControlTypeId.0);
    assert!(logic::CT_TABLE == UIA_TableControlTypeId.0);
};

pub(crate) struct WindowTarget {
    pub(crate) pid: u32,
}

/// True on Windows 11 (OS build >= 22000), cached once for the process.
pub(crate) fn is_windows_11() -> bool {
    static WIN11: OnceLock<bool> = OnceLock::new();
    *WIN11.get_or_init(|| current_os_build().is_some_and(|build| build >= WINDOWS_11_BUILD))
}

fn current_os_build() -> Option<u32> {
    let subkey = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let name = wide("CurrentBuildNumber");
    let mut buffer = [0u16; 32];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: NUL-terminated names and valid output buffer with its byte size.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end]).trim().parse().ok()
}

/// Validates that `window` exists, is accessible, and belongs to a supported app/class.
pub(crate) fn window_target(window: isize) -> Option<WindowTarget> {
    if window == 0 {
        return None;
    }
    let handle = hwnd(window);
    // SAFETY: `IsWindow` safely validates any HWND value.
    if !unsafe { IsWindow(Some(handle)) }.as_bool() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `handle` is an HWND and `pid` is a valid out pointer.
    let tid = unsafe { GetWindowThreadProcessId(handle, Some(&mut pid)) };
    if tid == 0 || pid == 0 {
        return None;
    }
    let exe_path = process_image_path(pid)?;
    let class_name = window_class_name(handle)?;
    if !logic::supports_for_os(&exe_path, Some(&class_name), is_windows_11()) {
        return None;
    }
    Some(WindowTarget { pid })
}

fn process_image_path(pid: u32) -> Option<String> {
    // SAFETY: handle is owned by `OwnedHandle` and closed on drop.
    let process =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `process.0` is valid and `buffer` holds `len` UTF-16 code units.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

fn window_class_name(handle: HWND) -> Option<String> {
    let mut buffer = [0u16; 256];
    // SAFETY: `buffer` is valid for its full length.
    let len = unsafe { GetClassNameW(handle, &mut buffer) };
    if len <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// Fast responsiveness and UIPI gate before touching UI Automation.
///
/// Rejects cross-process hung windows in ~50 ms and elevated windows blocked by UIPI.
fn responds_in_time(handle: HWND) -> bool {
    let mut result = 0usize;
    // SAFETY: `WM_NULL` is a no-op message with valid output pointer.
    let ok = unsafe {
        SendMessageTimeoutW(
            handle,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            HUNG_CHECK_MS,
            Some(&mut result),
        )
    };
    ok != LRESULT(0)
}

/// RAII MTA COM apartment for a single worker call.
struct ComApartment {
    should_uninit: bool,
}

impl ComApartment {
    fn enter() -> Option<Self> {
        // SAFETY: initializes COM on the current worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Some(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                should_uninit: false,
            })
        } else {
            None
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: balanced with `CoInitializeEx` on this same thread, after all COM
            // interfaces created in this scope have already been dropped.
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn read_window(window: isize, token: &CancelToken) -> Tabs {
    if token.is_cancelled() {
        return Tabs::empty();
    }
    let handle = hwnd(window);
    if !responds_in_time(handle) {
        return Tabs::empty();
    }
    let Some(_com) = ComApartment::enter() else {
        return Tabs::empty();
    };
    // Run inside an inner block so every COM interface drops before `_com`.
    {
        let Ok(tree) = UiaTree::new(handle) else {
            return Tabs::empty();
        };
        logic::read_tabs(&tree, || token.is_cancelled())
    }
}

#[cfg(all(test, feature = "test-support"))]
pub(crate) fn read_window_visited(window: isize) -> usize {
    let handle = hwnd(window);
    if !responds_in_time(handle) {
        return 0;
    }
    let Some(_com) = ComApartment::enter() else {
        return 0;
    };
    {
        let Ok(tree) = UiaTree::new(handle) else {
            return 0;
        };
        logic::read_tabs_with_visited(&tree, || false).1
    }
}

pub(crate) fn select_window(window: isize, target: &Tab, token: &CancelToken) -> bool {
    if token.is_cancelled() {
        return false;
    }
    let handle = hwnd(window);
    if !responds_in_time(handle) {
        return false;
    }
    let Some(_com) = ComApartment::enter() else {
        return false;
    };
    // Run inside an inner block so every COM interface drops before `_com`.
    {
        let Ok(tree) = UiaTree::new(handle) else {
            return false;
        };
        logic::select_tab(&tree, target, || token.is_cancelled())
    }
}

struct UiaTree {
    hwnd: HWND,
    uia: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    cache: IUIAutomationCacheRequest,
    tab_item_cond: windows::Win32::UI::Accessibility::IUIAutomationCondition,
}

impl UiaTree {
    fn new(hwnd: HWND) -> windows::core::Result<Self> {
        // SAFETY: COM is initialized on this thread by `ComApartment`.
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(uia2) = uia.cast::<IUIAutomation2>() {
                let _ = uia2.SetConnectionTimeout(UIA_CONN_TIMEOUT_MS);
                let _ = uia2.SetTransactionTimeout(UIA_TX_TIMEOUT_MS);
            }
            let walker = uia.ControlViewWalker()?;
            let tab_item_cond = uia.CreatePropertyCondition(
                UIA_ControlTypePropertyId,
                &VARIANT::from(UIA_TabItemControlTypeId.0),
            )?;
            let cache = make_tab_cache(&uia)?;
            Ok(Self {
                hwnd,
                uia,
                walker,
                cache,
                tab_item_cond,
            })
        }
    }
}

fn make_tab_cache(uia: &IUIAutomation) -> windows::core::Result<IUIAutomationCacheRequest> {
    // SAFETY: `uia` is a valid COM interface on an initialized MTA thread.
    unsafe {
        let req = uia.CreateCacheRequest()?;
        req.AddProperty(UIA_NamePropertyId)?;
        req.AddProperty(UIA_SelectionItemIsSelectedPropertyId)?;
        req.AddProperty(UIA_RuntimeIdPropertyId)?;
        req.AddPattern(UIA_LegacyIAccessiblePatternId)?;
        req.AddPattern(UIA_SelectionItemPatternId)?;
        // Never walk into `Document` elements when caching.
        let doc_cond = uia.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &VARIANT::from(UIA_DocumentControlTypeId.0),
        )?;
        let not_doc = uia.CreateNotCondition(&doc_cond)?;
        let ctrl_view = uia.ControlViewCondition()?;
        let filter = uia.CreateAndCondition(&ctrl_view, &not_doc)?;
        req.SetTreeFilter(&filter)?;
        req.SetTreeScope(TreeScope_Element)?;
        Ok(req)
    }
}

impl TabTree for UiaTree {
    type Node = IUIAutomationElement;

    fn root(&self) -> Option<Self::Node> {
        // SAFETY: `self.uia` is valid and `self.hwnd` was checked before creating `UiaTree`.
        unsafe { self.uia.ElementFromHandle(self.hwnd) }.ok()
    }

    fn control_type(&self, node: &Self::Node) -> Option<i32> {
        // SAFETY: `node` is a valid UIA element.
        unsafe { node.CurrentControlType() }.ok().map(|ct| ct.0)
    }

    fn first_child(&self, node: &Self::Node) -> Option<Self::Node> {
        // SAFETY: `self.walker` and `node` are valid UIA COM objects.
        unsafe { self.walker.GetFirstChildElement(node) }.ok()
    }

    fn next_sibling(&self, node: &Self::Node) -> Option<Self::Node> {
        // SAFETY: `self.walker` and `node` are valid UIA COM objects.
        unsafe { self.walker.GetNextSiblingElement(node) }.ok()
    }

    fn cached_tab_items(&self, container: &Self::Node) -> Vec<RawTab<Self::Node>> {
        // SAFETY: `TreeScope_Children` inspects only direct children of `container`
        // (never descending into any `Document` subtree) in a single cached call.
        let Ok(arr) = (unsafe {
            container.FindAllBuildCache(TreeScope_Children, &self.tab_item_cond, &self.cache)
        }) else {
            return Vec::new();
        };
        // SAFETY: `arr` is a valid `IUIAutomationElementArray`.
        let Ok(len) = (unsafe { arr.Length() }) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(len.max(0) as usize);
        for i in 0..len {
            // SAFETY: `0 <= i < len`.
            let Ok(el) = (unsafe { arr.GetElement(i) }) else {
                continue;
            };
            out.push(read_cached_tab(el));
        }
        out
    }

    fn activate_default(&self, node: &Self::Node) -> bool {
        // SAFETY: tries cached LegacyIAccessible pattern first, then live pattern.
        unsafe {
            let pat = node
                .GetCachedPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                    UIA_LegacyIAccessiblePatternId,
                )
                .or_else(|_| {
                    node.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                        UIA_LegacyIAccessiblePatternId,
                    )
                });
            pat.is_ok_and(|p| p.DoDefaultAction().is_ok())
        }
    }

    fn activate_select(&self, node: &Self::Node) -> bool {
        // SAFETY: tries cached SelectionItem pattern first, then live pattern.
        unsafe {
            let pat = node
                .GetCachedPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                .or_else(|_| {
                    node.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                        UIA_SelectionItemPatternId,
                    )
                });
            pat.is_ok_and(|p| p.Select().is_ok())
        }
    }
}

fn read_cached_tab(el: IUIAutomationElement) -> RawTab<IUIAutomationElement> {
    // SAFETY: reading properties requested in `make_tab_cache`.
    let title = unsafe { el.CachedName() }
        .map(bstr_to_string)
        .unwrap_or_default();
    // SAFETY: reading cached `SelectionItemIsSelected` property.
    let active = unsafe { el.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId) }
        .ok()
        .and_then(|v| bool::try_from(&v).ok())
        .unwrap_or(false);
    let runtime_id = cached_runtime_id(&el);
    RawTab {
        node: el,
        title,
        active,
        runtime_id,
    }
}

fn cached_runtime_id(el: &IUIAutomationElement) -> Vec<i32> {
    // SAFETY: reading cached `RuntimeId` variant.
    if let Ok(variant) = unsafe { el.GetCachedPropertyValue(UIA_RuntimeIdPropertyId) }
        && let Some(ids) = runtime_id_from_variant(&variant)
    {
        return ids;
    }
    // Fallback to live `GetRuntimeId` if the provider omitted it from cache.
    // SAFETY: returned `SAFEARRAY` is owned and freed by `OwnedSafeArray`.
    let Ok(psa) = (unsafe { el.GetRuntimeId() }) else {
        return Vec::new();
    };
    let owned = OwnedSafeArray(psa);
    read_i32_safearray(owned.0).unwrap_or_default()
}

fn runtime_id_from_variant(variant: &VARIANT) -> Option<Vec<i32>> {
    // SAFETY: inspecting the `vt` discriminator of an initialized `VARIANT`.
    let inner = unsafe { &variant.Anonymous.Anonymous };
    if inner.vt.0 != (VT_ARRAY.0 | VT_I4.0) {
        return None;
    }
    // SAFETY: `vt == VT_ARRAY | VT_I4`, so `parray` is the active union member.
    let psa = unsafe { inner.Anonymous.parray };
    read_i32_safearray(psa)
}

fn read_i32_safearray(psa: *const SAFEARRAY) -> Option<Vec<i32>> {
    if psa.is_null() {
        return None;
    }
    // SAFETY: `psa` is a non-null 1D `VT_I4` `SAFEARRAY` whose lock is paired with
    // `SafeArrayUnaccessData` via `SafeArrayLock`.
    unsafe {
        if SafeArrayGetDim(psa) != 1 {
            return None;
        }
        let lbound = SafeArrayGetLBound(psa, 1).ok()?;
        let ubound = SafeArrayGetUBound(psa, 1).ok()?;
        if ubound < lbound {
            return Some(Vec::new());
        }
        let len = usize::try_from(ubound - lbound + 1).ok()?;
        let mut data: *mut c_void = std::ptr::null_mut();
        SafeArrayAccessData(psa, &mut data).ok()?;
        let _lock = SafeArrayLock(psa);
        if data.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(data.cast::<i32>(), len);
        Some(slice.to_vec())
    }
}

struct SafeArrayLock(*const SAFEARRAY);
impl Drop for SafeArrayLock {
    fn drop(&mut self) {
        // SAFETY: paired with `SafeArrayAccessData` on the same pointer.
        let _ = unsafe { SafeArrayUnaccessData(self.0) };
    }
}

struct OwnedSafeArray(*mut SAFEARRAY);
impl Drop for OwnedSafeArray {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: sole owner of the `SAFEARRAY` returned by `GetRuntimeId`.
            let _ = unsafe { SafeArrayDestroy(self.0) };
        }
    }
}

fn bstr_to_string(b: BSTR) -> String {
    String::from_utf16_lossy(&b)
}
