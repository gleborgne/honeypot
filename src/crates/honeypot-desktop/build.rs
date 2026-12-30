//! Embeds the HoneyPot icon in the Windows executable. GPUI loads icon resource 1 for the
//! window and the taskbar; Explorer shows it on the .exe file. A development build gets the blue bee.

fn main() {
    // Not CARGO_CFG_DEBUG_ASSERTIONS: Cargo does not set it from the profile.
    let name = if std::env::var("PROFILE").as_deref() == Ok("release") {
        "honeypot"
    } else {
        "honeypot-dev"
    };
    println!("cargo:rerun-if-changed=assets/{name}.rc");
    println!("cargo:rerun-if-changed=assets/logo/{name}.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(format!("assets/{name}.rc"), embed_resource::NONE)
            .manifest_optional()
            .expect("cannot embed the Windows icon resource");
    }
}
