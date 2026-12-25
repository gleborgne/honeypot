//! Batches whose files were written by commands: no agent says which ones, Git does.

use std::path::Path;

use super::*;

/// The agent writes these files with a command.
async fn command_writes(env: &Env, run: &str, lead: &Puppet, folder: &Path, files: &[&str]) {
    let command = format!("generate {}", files.join(" "));
    lead.runs(&command);
    let journal = env.folder_of(run).run_events(&run.into());
    wait_for("the command in the journal", || async {
        let text = std::fs::read_to_string(&journal).unwrap();
        text.contains(&command).then_some(())
    })
    .await;
    for file in files {
        std::fs::write(folder.join(file), &command).unwrap();
    }
    lead.ran(&command);
}

async fn asks(s: &Setup, text: &str) -> Puppet {
    s.write(text).await;
    answering(s, text).await
}

/// Git read the folders after what just happened: what the human writes now is theirs.
async fn folders_read(env: &Env, run: &str) {
    let now = jiff::Timestamp::now();
    let file = env.folder_of(run).run_folder_marks(&run.into());
    wait_for("the folders read", || async {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let marks: Value = serde_json::from_str(&text).ok()?;
        let folders = marks["folders"].as_object()?;
        let read = folders.values().flat_map(|m| m.as_array().unwrap());
        let mut from = read.map(|m| m["from"].as_str().unwrap().parse::<jiff::Timestamp>());
        from.any(|from| from.unwrap() > now).then_some(())
    })
    .await;
}

/// A crash of the tests still lets the agent say that it ended: a real one does not.
fn killed(journal: &Path) {
    let text = std::fs::read_to_string(journal).unwrap();
    let last = text.trim_end().rfind('\n').unwrap() + 1;
    if text[last..].contains("\"agent_status_changed\"") {
        std::fs::write(journal, &text[..last]).unwrap();
    }
}

fn at_least(entry: &Value, count: u32) {
    let files = &entry["facts"]["files"];
    assert_eq!(files["count"], count, "{entry}");
    assert_eq!(files["exact"], false, "{entry}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_of_commands_alone_makes_an_entry_and_a_question_none() {
    let env = Env::new();
    let s = start(&env, false).await;
    let folder = env.worktree_of(&s.run);
    command_writes(&env, &s.run, &s.lead, &folder, &["a.txt"]).await;
    ends(&s.lead, "The first file is there.").await;
    at_least(&s.entries(1).await[0], 1);

    let lead = asks(&s, "Two more, please.").await;
    command_writes(&env, &s.run, &lead, &folder, &["b.txt", "c.txt"]).await;
    ends(&lead, "Here they are.").await;
    let entry = s.entries(2).await.remove(1);
    at_least(&entry, 2);
    assert_eq!(entry["asked"], json!(["Two more, please."]), "{entry}");

    // Looking with a command changes nothing, and what is already told is not told again.
    let lead = asks(&s, "How many are there?").await;
    lead.runs("ls");
    lead.ran("ls");
    ends(&lead, "Three.").await;
    folders_read(&env, &s.run).await;
    s.still(2).await;
    // The human changes a file: the agent, which only answers, did not.
    std::fs::write(folder.join("mine.txt"), "mine").unwrap();
    let lead = asks(&s, "Are you sure?").await;
    ends(&lead, "Yes.").await;
    s.still(2).await;

    // A file written with the tool of the harness, and another one by a command.
    let lead = asks(&s, "And the last ones.").await;
    lead.writes("d.txt");
    command_writes(&env, &s.run, &lead, &folder, &["a.txt", "d.txt", "e.txt"]).await;
    ends(&lead, "All is there.").await;
    let entry = s.entries(3).await.remove(2);
    let count = entry["facts"]["files"]["count"].as_u64().unwrap();
    // One more when the agent began before the folder was read: the file of the human.
    assert!((3..=4).contains(&count), "{entry}");
    assert_eq!(closed(&env, &s.task), 3);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_loses_no_batch_of_commands_and_writes_none_twice() {
    let env = Env::new();
    let mut s = start(&env, false).await;
    let folder = env.worktree_of(&s.run);
    command_writes(&env, &s.run, &s.lead, &folder, &["a.txt"]).await;
    ends(&s.lead, "The first file is there.").await;
    s.entries(1).await;

    // Between two batches: the marks are still there.
    s.service.crash();
    s.service = Running::start(config(&env, &s.puppets));
    s.still(1).await;
    let lead = asks(&s, "One more, please.").await;
    command_writes(&env, &s.run, &lead, &folder, &["b.txt"]).await;
    // During a batch: its end is written at the next start.
    s.still(1).await;
    s.service.crash();
    killed(&env.folder_of(&s.run).run_events(&s.run.as_str().into()));
    for crash in [true, false] {
        s.service = Running::start(config(&env, &s.puppets));
        s.entries(2).await;
        let entry = s.still(2).await.remove(1);
        at_least(&entry, 1);
        assert_eq!(entry["outcome"], "interrupted", "{entry}");
        assert_eq!(closed(&env, &s.task), 2);
        match crash {
            true => s.service.crash(),
            false => s.service.shutdown(),
        }
    }

    // Without the marks, the service goes on as before: nothing is guessed.
    std::fs::remove_file(
        env.folder_of(&s.run)
            .run_folder_marks(&s.run.as_str().into()),
    )
    .unwrap();
    s.service = Running::start(config(&env, &s.puppets));
    s.still(2).await;
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn in_the_folder_of_the_human_only_a_command_is_a_proof() {
    let env = Env::new();
    let mut s = start(&env, false).await;
    s.task = s.service.new_task("In my folder").await;
    s.run = launch_in(&s.service, &s.task, "current_branch").await;
    s.lead = s.puppets.wait("lead", 1).await;
    s.lead.writes("src/cache.rs");
    std::fs::write(env.repo.join("mine.txt"), "mine").unwrap();
    ends(&s.lead, "The cache is there.").await;
    // What the agents said, and nothing of the human.
    at_least(&s.entries(1).await[0], 1);

    let lead = asks(&s, "Why a cache?").await;
    std::fs::write(env.repo.join("mine too.txt"), "mine").unwrap();
    ends(&lead, "It is faster.").await;
    s.still(1).await;

    let lead = asks(&s, "Generate the pages.").await;
    command_writes(&env, &s.run, &lead, &env.repo, &["page.txt"]).await;
    ends(&lead, "Done.").await;
    let entry = s.entries(2).await.remove(1);
    assert_eq!(entry["facts"]["files"]["exact"], false, "{entry}");
    assert_eq!(entry["asked"], json!(["Generate the pages."]), "{entry}");
    s.service.shutdown();
}
