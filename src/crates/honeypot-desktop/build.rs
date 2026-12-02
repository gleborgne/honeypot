//! Embeds the HoneyPot icon in the Windows executable. GPUI loads icon resource 1 for the
//! window and the taskbar; Explorer shows it on the .exe file.

fn main() {
    println!("cargo:rerun-if-changed=assets/honeypot.rc");
    println!("cargo:rerun-if-changed=assets/logo/honeypot.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/honeypot.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("cannot embed the Windows icon resource");
    }
}
