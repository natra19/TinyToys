//! Compiles the settings window, the notice and the tray, and puts the bundled
//! PresentMon next to the app.

use std::error::Error;
use std::path::Path;

use sha2::{Digest, Sha256};

const ICON: &str = "ui/logo/TinyToys.ico";
/// Asks Windows for the segment heap, which gives freed memory back sooner. Nothing else:
/// winit sets the DPI awareness when it starts.
const MANIFEST: &str = "tinytoys.manifest";
const PRESENTMON_DIR: &str = "../../third_party/presentmon";
const PRESENTMON_SHA256: &str = "809c339627136cb618b1c702a330045614d90bed42a9a4c74f0d817d8142845a";
/// (name in the repository, name next to the app)
const PRESENTMON_FILES: [(&str, &str); 4] = [
    ("PresentMon-2.6.1-x64.exe", "PresentMon-2.6.1-x64.exe"),
    ("LICENSE.txt", "PresentMon-LICENSE.txt"),
    ("THIRD_PARTY.txt", "PresentMon-THIRD_PARTY.txt"),
    ("CEREAL.txt", "PresentMon-CEREAL.txt"),
];

fn main() -> Result<(), Box<dyn Error>> {
    delay_load_media_foundation();
    embed_resources()?;
    bundle_presentmon()?;
    let debug = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    // the overlay's drawing is the module's own, so that the preview is what is shown
    let mut libraries = tt_ui::library_paths();
    let overlay = std::env::current_dir()?.join("../../crates/modules/performance/ui");
    libraries.insert("performance".to_owned(), overlay);
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(libraries)
        // the component tests find elements through the debug info
        .with_debug_info(debug);
    slint_build::compile_with_config("ui/app.slint", config)?;
    Ok(())
}

/// The logo (16 to 256 px) and the version of the exe, for Explorer, Start and the taskbar,
/// and the manifest.
fn embed_resources() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={ICON}");
    println!("cargo::rerun-if-changed={MANIFEST}");
    let resource_path = |name: &str| -> std::io::Result<String> {
        let path = std::env::current_dir()?.join(name);
        Ok(path.display().to_string().replace('\\', "/"))
    };
    let icon = resource_path(ICON)?;
    let manifest = resource_path(MANIFEST)?;
    let version = std::env::var("CARGO_PKG_VERSION")?;
    let part = |name: &str| std::env::var(name);
    let numbers = format!(
        "{},{},{},0",
        part("CARGO_PKG_VERSION_MAJOR")?,
        part("CARGO_PKG_VERSION_MINOR")?,
        part("CARGO_PKG_VERSION_PATCH")?
    );
    let script = format!(
        r#"1 ICON "{icon}"
1 24 "{manifest}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
{{
  BLOCK "StringFileInfo"
  {{
    BLOCK "040904b0"
    {{
      VALUE "FileDescription", "TinyToys"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "tinytoys"
      VALUE "OriginalFilename", "tinytoys.exe"
      VALUE "ProductName", "TinyToys"
      VALUE "ProductVersion", "{version}"
    }}
  }}
  BLOCK "VarFileInfo"
  {{
    VALUE "Translation", 0x409, 1200
  }}
}}
"#
    );
    let file = Path::new(&std::env::var("OUT_DIR")?).join("tinytoys.rc");
    std::fs::write(&file, script)?;
    embed_resource::compile(&file, embed_resource::NONE).manifest_optional()?;
    Ok(())
}

/// Windows N editions have no Media Foundation until the Media Feature Pack is added. The
/// app must still start there: these DLLs are loaded at the first recording, after
/// `tt_win::record::video::available` found them.
fn delay_load_media_foundation() {
    if std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc") {
        for dll in ["mfplat.dll", "mfreadwrite.dll"] {
            println!("cargo::rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo::rustc-link-arg-bins=delayimp.lib");
    }
}

fn bundle_presentmon() -> Result<(), Box<dyn Error>> {
    // OUT_DIR is <profile>/build/<package>-<hash>/out, in newer Cargo versions
    // <profile>/build/<package>/<hash>/out
    let out = std::env::var("OUT_DIR")?;
    let profile = Path::new(&out)
        .ancestors()
        .find(|folder| folder.ends_with("build"))
        .and_then(Path::parent)
        .ok_or("OUT_DIR has no profile folder")?;
    for (name, placed) in PRESENTMON_FILES {
        let source = Path::new(PRESENTMON_DIR).join(name);
        let target = profile.join(placed);
        println!("cargo::rerun-if-changed={}", source.display());
        println!("cargo::rerun-if-changed={}", target.display());
        let bytes = std::fs::read(&source)?;
        if name.ends_with(".exe") {
            check_hash(&bytes)?;
        }
        // leave an equal file alone: a running capture holds it
        if std::fs::read(&target).ok().as_deref() != Some(bytes.as_slice()) {
            std::fs::write(&target, bytes)?;
        }
    }
    Ok(())
}

fn check_hash(bytes: &[u8]) -> Result<(), Box<dyn Error>> {
    let found: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if found != PRESENTMON_SHA256 {
        return Err(format!("PresentMon has SHA-256 {found}, expected {PRESENTMON_SHA256}").into());
    }
    Ok(())
}
