//! Embeds the `longPathAware` application manifest in the Windows binary.
//!
//! Only the MSVC linker is handled; other toolchains build without the manifest
//! (HoneyPot still absolutizes its paths, which get the `\\?\` form from std).

fn main() {
    // Read when the script runs, not when it is compiled: worktrees that share a target
    // folder also share the compiled script, and `env!` would keep the path of the
    // worktree that compiled it, even once that worktree is deleted.
    let crate_dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("set by cargo");
    let manifest = std::path::Path::new(&crate_dir).join("../../windows/long-path-aware.manifest");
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
