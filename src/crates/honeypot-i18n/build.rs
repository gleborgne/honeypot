fn main() {
    // Recompile when a locale file changes (the catalogue is embedded at compile time).
    println!("cargo:rerun-if-changed=locales");
}
