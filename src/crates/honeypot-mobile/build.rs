//! Makes Cargo embed the phone page again when it changes, even when it was missing before.
//!
//! The embedding macro only names the files it finds: a program built without the page records
//! nothing to watch, and a later build would reuse it, empty.

use std::path::Path;

/// The folder `page.rs` embeds.
const PAGE: &str = "../../mobile-web/dist";

fn main() {
    // Cargo scans a folder for newer files, but holds a missing one as always changed, which
    // would build this crate again every time. Git ignores the folder, empty or not.
    if let Err(error) = std::fs::create_dir_all(Path::new(PAGE)) {
        println!("cargo:warning=the folder of the phone page cannot be made: {error}");
    }
    println!("cargo:rerun-if-changed={PAGE}");
    println!("cargo:rerun-if-changed=build.rs");
}
