//! Prints the models each installed harness offers: `cargo run -p honeypot-harness --example
//! list_models`. Asks the real CLIs, without any LLM call.

use honeypot_core::HarnessKind;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    for kind in [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Antigravity,
        HarnessKind::Opencode,
        HarnessKind::Pi,
    ] {
        let start = std::time::Instant::now();
        let answer = honeypot_harness::models::list(kind).await;
        println!("== {kind} ({:.1} s)", start.elapsed().as_secs_f32());
        match answer {
            Ok(found) => {
                println!("default: {:?}", found.default.map(|m| (m.id, m.name)));
                for m in found.models {
                    println!("  {} | {} | {:?}", m.id, m.name, m.efforts);
                }
            }
            Err(e) => println!("  {e}"),
        }
    }
}
