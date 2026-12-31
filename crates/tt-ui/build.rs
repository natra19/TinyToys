//! Compiles the gallery and the test harness; consumers of the library skip this.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "gallery")]
    gallery::compile()?;
    Ok(())
}

#[cfg(feature = "gallery")]
mod gallery {
    use std::collections::HashMap;
    use std::path::PathBuf;

    pub(crate) fn compile() -> Result<(), slint_build::CompileError> {
        let ui = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
        let config = slint_build::CompilerConfiguration::new()
            .with_library_paths(HashMap::from([("tt-ui".into(), ui)]))
            .with_debug_info(true);
        slint_build::compile_with_config("examples/gallery.slint", config)
    }
}
