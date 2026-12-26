//! The Markdown files nobody published, in the entry of the batch that wrote them.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_entry_names_the_files_its_own_batch_forgot_to_publish() {
    let env = Env::new();
    let s = start(&env, false).await;
    let folder = env.worktree_of(&s.run);
    let writes = |lead: &Puppet, name: &str| {
        std::fs::write(folder.join(name), format!("# {name}\n\nText.\n")).unwrap();
        lead.writes(&folder.join(name).display().to_string());
    };
    writes(&s.lead, "audit.md");
    writes(&s.lead, "cache.rs");
    std::fs::write(folder.join("mine.md"), "Mine.\n").unwrap();
    ends(&s.lead, "The audit is there.").await;
    let entry = s.entries(1).await.remove(0);
    assert_eq!(entry["facts"]["orphans"], json!(["audit.md"]), "{entry}");

    // Told once: the next entry only has what came after.
    s.write("And the plan?").await;
    let lead = answering(&s, "And the plan?").await;
    writes(&lead, "plan.md");
    ends(&lead, "Here it is.").await;
    let entry = s.entries(2).await.remove(1);
    assert_eq!(entry["facts"]["orphans"], json!(["plan.md"]), "{entry}");
    s.service.shutdown();
}
