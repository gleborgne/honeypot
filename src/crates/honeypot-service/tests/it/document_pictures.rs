//! The pictures of the documents: kept when the document is published, read by the clients.

use crate::common::*;
use crate::documents::start;
use reqwest::StatusCode;
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe menu";

fn report(path: &std::path::Path) -> Value {
    json!({
        "name": "menu", "kind": "report", "title": "The menu", "summary": "Done.", "path": path,
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_outlives_the_draft_that_shows_it() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let drafts = env.task_folder(&s.task).run_drafts(&s.run.as_str().into());
    let draft = drafts.join("menu.md");
    std::fs::write(
        &draft,
        "# The menu\n\n![after](shots/my%20menu.png)\n\n![web](https://e.test/a.png)\n",
    )
    .unwrap();

    // The user would see a hole: the agent hears of it.
    let error = lead.refused("publish_document", report(&draft)).await;
    assert!(error.contains("shots/my%20menu.png"), "{error}");
    std::fs::create_dir_all(drafts.join("shots")).unwrap();
    std::fs::write(drafts.join("shots/my menu.png"), "not a picture").unwrap();
    lead.refused("publish_document", report(&draft)).await;

    std::fs::write(drafts.join("shots/my menu.png"), PNG).unwrap();
    let published = lead.ok("publish_document", report(&draft)).await;
    assert_eq!(published["version"], 1);
    // The same again is no new version.
    let again = lead.ok("publish_document", report(&draft)).await;
    assert_eq!(again["version"], 1);
    std::fs::remove_dir_all(&drafts).unwrap();

    let document = s.service.get(&format!("{}/menu", s.documents)).await;
    let text = document["text"].as_str().unwrap().to_owned();
    assert!(text.contains("![web](https://e.test/a.png)"), "{text}");
    let (_, rest) = text.split_once("![after](pictures/").expect("a kept link");
    let (file, _) = rest.split_once(')').unwrap();
    let get = |file: String| {
        let url = s.service.url(&format!("/tasks/{}/pictures/{file}", s.task));
        reqwest::Client::new()
            .get(url)
            .bearer_auth(&s.service.token)
            .send()
    };
    let answer = get(file.to_owned()).await.unwrap();
    assert_eq!(answer.headers()["content-type"], "image/png");
    assert_eq!(answer.bytes().await.unwrap(), PNG);
    for other in ["..%2Fmenu.md".to_owned(), format!("{}.png", "0".repeat(32))] {
        assert_eq!(get(other).await.unwrap().status(), StatusCode::NOT_FOUND);
    }

    // An agent that read the document publishes its text again: the picture is still there.
    let next = json!({
        "name": "menu", "kind": "report", "title": "The menu", "summary": "Done.",
        "content": format!("{text}\nAnd the button.\n"),
    });
    assert_eq!(lead.ok("publish_document", next).await["version"], 2);
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_outside_the_folders_of_the_agent_is_refused() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let private = env.task_folder(&s.task).private_dir().join("mine.png");
    std::fs::create_dir_all(private.parent().unwrap()).unwrap();
    std::fs::write(&private, PNG).unwrap();
    let address = private.display().to_string().replace('\\', "/");
    let document = json!({
        "name": "menu", "title": "The menu", "summary": "Done.",
        "content": format!("![a](<{address}>)"),
    });
    let error = lead.refused("publish_document", document).await;
    assert!(error.contains("outside your folders"), "{error}");
    s.service.shutdown();
}
