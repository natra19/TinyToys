//! The test binary must see every monitor in its own physical pixels, as the app does.

fn main() {
    let manifest = format!("{}/dpi.manifest", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rerun-if-changed=dpi.manifest");
    println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-tests=/MANIFESTINPUT:{manifest}");
}
