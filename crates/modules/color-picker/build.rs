//! Compiles the magnifier and the Color details window.

fn main() -> Result<(), slint_build::CompileError> {
    let debug = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(tt_ui::library_paths())
        // the component tests find elements through the debug info
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/windows.slint", config)
}
