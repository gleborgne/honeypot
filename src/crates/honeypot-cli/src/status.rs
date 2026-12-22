//! `honeypot status`.

use honeypot_i18n::t;
use serde_json::Value;

use crate::client::{Client, translate_or};
use crate::{items, text};

pub(super) async fn status(client: &Client) -> anyhow::Result<()> {
    let status = client.get("/status").await?;
    println!(
        "{}",
        t!("cli.status.running", version = text(&status, "version"))
    );
    println!("{}", t!("cli.status.root", path = text(&status, "root")));
    println!(
        "{}",
        t!("cli.status.data", path = text(&status, "data_dir"))
    );
    println!(
        "{}",
        t!(
            "cli.status.projects",
            count = items(&status, "projects").len()
        )
    );
    println!(
        "{}",
        t!(
            "cli.status.live",
            count = items(&status, "live_executions").len()
        )
    );
    let diagnostics = status.get("diagnostics").unwrap_or(&Value::Null);
    println!(
        "{}",
        t!(
            "cli.status.diagnostics",
            errors = diagnostics
                .get("errors")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            warnings = diagnostics
                .get("warnings")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        )
    );
    let interrupted = status
        .get("startup")
        .map_or(0, |s| items(s, "interrupted").len());
    if interrupted > 0 {
        println!("{}", t!("cli.status.interrupted", count = interrupted));
    }
    // Host warnings: codes from the service, translated here.
    for code in items(&status, "warnings").iter().filter_map(Value::as_str) {
        println!(
            "{}",
            t!(
                "cli.status.warning",
                text = translate_or("cli.status.warnings", code)
            )
        );
    }
    Ok(())
}
