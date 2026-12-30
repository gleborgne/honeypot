//! Which document is the result of which run, and the files the agents forgot to publish.

use crate::common::*;
use crate::documents::{Setup, audit, start};
use honeypot_core::ExecutionId;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn report(name: &str, text: &str) -> Value {
    json!({
        "name": name, "kind": "report", "title": name, "summary": text,
        "content": format!("# {name}\n\n{text}\n"),
    })
}

async fn result(s: &Setup, query: &str) -> Value {
    let path = format!("/tasks/{}/result{query}", s.task);
    s.service.get(&path).await
}

async fn another_run(s: &Setup) -> String {
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    let body = json!({ "orchestration": "team", "mode": "worktree" });
    let run = s.service.post(&path, body).await;
    run["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_last_report_of_the_agent_in_charge_is_the_one_to_read() {
    let env = Env::new();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", report("bilan", "Done.")).await;
    lead.ok("publish_document", audit()).await;
    let spawn = json!({ "profile": "fake-analyst", "task": "Fix it." });
    lead.ok("spawn_agent", spawn).await;
    let helper = s.puppets.wait("fake-analyst", 0).await;
    helper
        .ok("publish_document", report("part", "A part."))
        .await;
    let one = |all: Value, said: fn(&Value) -> bool| -> Value {
        let all = all.as_array().unwrap().iter();
        let mut found = all.filter(|d| said(d));
        let one = found.next().unwrap().clone();
        assert_eq!((&one["name"], found.next()), (&json!("bilan"), None));
        one
    };
    let listed = s.service.get(&s.documents).await;
    assert_eq!(
        one(listed, |d| d["latest_report"] == true)["changes_since"],
        0
    );
    let path = format!("/tasks/{}", s.task);
    let names = s.service.get(&path).await["document_names"].clone();
    assert_eq!(
        one(names, |d| d["report"].is_object())["report"]["unread"],
        true
    );

    let read = format!("{}/bilan/read", s.documents);
    s.service.post(&read, json!({ "version": 1 })).await;
    let names = s.service.get(&path).await["document_names"].clone();
    assert_eq!(
        one(names, |d| d["report"].is_object())["report"]["unread"],
        false
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_variant_has_its_own_result_even_after_a_restart() {
    let env = Env::new();
    let mut s = start(&env).await;
    let first = s.puppets.wait("lead", 0).await;
    assert_eq!(result(&s, "").await["document"], Value::Null);
    let (one, two) = (s.run.clone(), another_run(&s).await);
    let second = s.puppets.wait("lead", 1).await;
    first
        .ok("publish_document", report("cache", "Use a cache."))
        .await;
    second
        .ok("publish_document", report("index", "Add an index."))
        .await;
    first
        .ok("publish_document", report("cache", "Use a small cache."))
        .await;

    s.service.crash();
    s.service = env.start();
    for (run, name, version) in [(&one, "cache", 2), (&two, "index", 1)] {
        let result = result(&s, &format!("?execution={run}")).await;
        assert_eq!(result["document"]["name"], name, "{result}");
        assert_eq!(result["document"]["version"], version);
        assert_eq!(result["target"]["execution"], run.as_str());
        assert_eq!(result["author"]["name"], "lead");
        assert_eq!(result["stale"], 0);
    }
    let old = result(&s, &format!("?execution={one}&version=1")).await;
    assert_eq!(old["document"]["summary"], "Use a cache.", "{old}");
    assert_eq!(old["document"]["last_version"], 2);
    for query in [
        format!("?execution={two}&version=2"),
        "?execution=nope".to_owned(),
    ] {
        let path = format!("/tasks/{}/result{query}", s.task);
        let (status, error) = s.service.call(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    }
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_forgotten_file_is_published_or_ignored_for_good() {
    let env = Env::new();
    let mut s = start(&env).await;
    let run = another_run(&s).await;
    let lead = s.puppets.wait("lead", 1).await;
    let folder = env.worktree_of(&ExecutionId::from(run.clone()).to_string());
    std::fs::create_dir_all(folder.join("notes")).unwrap();
    for (path, text) in [
        ("README.md", "demo, better\n"),
        ("notes/cache.md", "# The cache\n\nIt is never emptied.\n"),
        ("notes/draft.md", "Nothing yet.\n"),
        ("notes/copy.md", "# index\n\nAdd an index.\n"),
        ("notes/by-hand.md", "Mine.\n"),
        ("notes/data.txt", "1\n"),
    ] {
        std::fs::write(folder.join(path), text).unwrap();
        if path != "notes/by-hand.md" {
            lead.writes(&folder.join(path).display().to_string());
        }
    }
    lead.writes("notes/gone.md");
    lead.ok("publish_document", report("index", "Add an index."))
        .await;
    let query = format!("?execution={run}");
    // Nothing is proposed while the agents work: they may still publish it.
    assert_eq!(result(&s, &query).await.get("orphans"), None);
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&run, "succeeded").await;
    let mut orphans = result(&s, &query).await["orphans"].clone();
    let orphans = orphans.as_array_mut().unwrap();
    orphans.sort_by_key(ToString::to_string);
    assert_eq!(orphans, &["notes/cache.md", "notes/draft.md"]);

    let gesture = |gesture: &str, path: &str| {
        let url = format!("/tasks/{}/orphans/{gesture}", s.task);
        (url, Some(json!({ "path": path, "execution": run })))
    };
    for path in ["notes/by-hand.md", "README.md", "../../task.yaml"] {
        for name in ["publish", "ignore"] {
            let (url, body) = gesture(name, path);
            let (status, error) = s.service.call(Method::POST, &url, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}: {error}");
        }
    }
    let (url, body) = gesture("ignore", "notes/draft.md");
    let (status, error) = s.service.call(Method::POST, &url, body).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let (url, body) = gesture("publish", "notes/cache.md");
    let (status, published) = s.service.call(Method::POST, &url, body).await;
    assert_eq!(status, StatusCode::CREATED, "{published}");
    let document = s.service.get(&format!("{}/cache", s.documents)).await;
    assert_eq!(document["title"], "The cache", "{document}");
    assert_eq!(document["author"]["execution"], run.as_str());
    assert!(folder.join("notes/cache.md").exists());

    s.service.shutdown();
    s.service = env.start();
    let list = format!("/tasks/{}/orphans{query}", s.task);
    assert_eq!(s.service.get(&list).await, json!([]));
    s.service.shutdown();
}
