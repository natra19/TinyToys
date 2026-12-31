use super::*;

#[test]
fn the_kind_holds_only_while_the_window_is_created() {
    let inside = create_tool_window(ToolWindow::Active, || {
        let nested = create_tool_window(ToolWindow::Inactive, creating_tool_window);
        (nested, creating_tool_window())
    });
    assert_eq!(
        inside,
        (Some(ToolWindow::Inactive), Some(ToolWindow::Active))
    );
    assert_eq!(creating_tool_window(), None);
}
