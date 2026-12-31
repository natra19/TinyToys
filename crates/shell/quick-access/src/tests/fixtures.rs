//! Invented layouts.

use std::path::PathBuf;

use tt_core::quick_access::OpenWindow;
use tt_win::shell_items::ShellTarget;

use crate::desktop::RunningWindow;

pub(crate) const SMALL: &str = r#"version = 1

[[group]]
name = "Tools"
color = "lilac"
icon = "wrench"
size = "wide"
[[group.item]]
type = "action"
id = "pick-color"
[[group.item]]
type = "action"
id = "awake-toggle"

[[group]]
name = "Đồ nghề"
color = "blue"
icon = "briefcase"
[[group.item]]
type = "app"
app_id = "Contoso.Mail"
name = "Contoso Mail"
[[group.item]]
type = "file"
path = '%USERPROFILE%\Documents\Ngân sách.xlsx'
[[group.item]]
type = "folder"
path = 'D:\Invented\Reports'
"#;

/// The same five pins, all loose in `Pinned`.
pub(crate) const LOOSE: &str = r#"version = 1

[[group]]
name = "Pinned"
[[group.item]]
type = "action"
id = "pick-color"
[[group.item]]
type = "action"
id = "awake-toggle"
[[group.item]]
type = "app"
app_id = "Contoso.Mail"
name = "Contoso Mail"
[[group.item]]
type = "file"
path = '%USERPROFILE%\Documents\Ngân sách.xlsx'
[[group.item]]
type = "folder"
path = 'D:\Invented\Reports'
"#;

pub(crate) fn mail() -> ShellTarget {
    ShellTarget::App("Contoso.Mail".into())
}

pub(crate) fn budget() -> ShellTarget {
    ShellTarget::File(PathBuf::from(r"C:\Users\Sample\Documents\Ngân sách.xlsx"))
}

pub(crate) fn window(id: isize, app_id: &str, title: &str, minimized: bool) -> RunningWindow {
    RunningWindow {
        id,
        pid: 100 + id as u32,
        title: title.into(),
        minimized,
        facts: OpenWindow {
            app_user_model_id: Some(app_id.into()),
            ..OpenWindow::default()
        },
    }
}
