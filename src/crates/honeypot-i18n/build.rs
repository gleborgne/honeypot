//! Keeps a copy of the catalogs for the debug builds: what they show when the source tree they were
//! built from is gone (a removed worktree that shared its build folder).

use std::path::Path;

fn main() {
    // Not the catalogs: a changed text must not compile every crate again. The copy may be a little
    // old, and serves only when the source tree cannot be read.
    println!("cargo:rerun-if-changed=build.rs");
    let out = std::env::var_os("OUT_DIR").expect("set by cargo");
    for file in ["en.yml", "fr.yml"] {
        // Read and written, not copied: a copy would keep the date and the read-only flag.
        let text = std::fs::read(Path::new("locales").join(file)).expect("a catalog to embed");
        std::fs::write(Path::new(&out).join(file), text).expect("a writable build folder");
    }
}
