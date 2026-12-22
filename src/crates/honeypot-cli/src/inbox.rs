//! `honeypot inbox`: what waits for a human decision.

use honeypot_i18n::t;

use crate::client::Client;
use crate::watch::Style;
use crate::{items, text};

pub(super) async fn inbox(client: &Client, style: Style) -> anyhow::Result<()> {
    let inbox = client.get("/inbox").await?;
    let pending = items(&inbox, "items");
    let proposals = items(&inbox, "proposals");
    if pending.is_empty() && proposals.is_empty() {
        println!("{}", t!("cli.inbox.empty"));
        return Ok(());
    }
    for item in pending {
        let title = match text(item, "task_title") {
            "" => text(item, "task"),
            title => title,
        };
        println!(
            "{}",
            style.magenta_bold(&t!(
                "cli.inbox.item",
                request = text(item, "request"),
                kind = text(item, "kind"),
                project = text(item, "project"),
                task = title
            ))
        );
        if text(item, "kind") == "permission" {
            println!(
                "  {}",
                t!(
                    "cli.inbox.permission",
                    agent = text(item, "agent"),
                    tool = text(item, "tool")
                )
            );
        } else {
            for line in text(item, "prompt").lines() {
                println!("  {line}");
            }
        }
        println!(
            "  {}",
            style.dim(&format!("execution {}", text(item, "execution")))
        );
    }
    for proposal in proposals {
        let title = proposal.get("proposal").map_or("", |p| text(p, "title"));
        println!(
            "{}",
            style.cyan(&t!(
                "cli.inbox.proposal",
                id = text(proposal, "id"),
                project = text(proposal, "project"),
                title = title
            ))
        );
    }
    Ok(())
}
