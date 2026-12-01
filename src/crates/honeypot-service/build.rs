//! Embeds the `longPathAware` application manifest in the Windows binary.
//!
//! Only the MSVC linker is handled; other toolchains build without the manifest
//! (HoneyPot still absolutizes its paths, which get the `\\?\` form from std).

fn main() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../windows/long-path-aware.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
    }
}
