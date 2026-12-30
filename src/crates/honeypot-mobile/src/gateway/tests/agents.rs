//! The agents of a task: their list, the page of one, a message to one.

use super::*;

/// The run of the big task of the mock, and one of its agents.
const TASK: &str = "/api/tasks/t-vague";

async fn crew(site: &Site, pass: &str) -> Vec<Value> {
    let task = site.read(TASK, pass).await.json();
    let sections = task["crew"].as_array().expect("sections").clone();
    let agents = |section: &Value| section["agents"].as_array().expect("agents").clone();
    sections.iter().flat_map(agents).collect()
}

/// The address of the agent `id`.
async fn page(site: &Site, pass: &str, id: &str) -> String {
    let crew = crew(site, pass).await;
    let row = crew.iter().find(|row| row["place"]["agent"] == id);
    let run = row.expect("the agent")["place"]["execution"].clone();
    format!("{TASK}/agents/{}/{id}", run.as_str().expect("a run"))
}

#[tokio::test]
async fn a_task_sorts_its_agents_by_what_they_are_at() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let task = site.read(TASK, &pass).await.json();
    let kinds: Vec<_> = (task["crew"].as_array().expect("sections").iter())
        .map(|section| section["kind"].as_str().expect("a kind").to_owned())
        .collect();
    let order = ["working", "waiting", "over"];
    let sorted: Vec<_> = order
        .iter()
        .filter(|kind| kinds.contains(&(**kind).to_owned()))
        .collect();
    assert_eq!(kinds.iter().collect::<Vec<_>>(), sorted);
    assert!(kinds.len() > 1, "{kinds:?}");
    for agent in task["agents"].as_array().expect("agents") {
        assert!(agent["place"]["agent"].is_string(), "{agent}");
    }
}

#[tokio::test]
async fn the_page_of_an_agent_tells_its_order_its_work_and_its_words() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = page(&site, &pass, "lot-6").await;
    let page = site.read(&path, &pass).await.json();
    let blocks = page["thread"]["blocks"].as_array().expect("blocks");
    let of = |kind: &str| blocks.iter().find(|block| block["type"] == kind);
    let order = of("order").expect("an order");
    assert_eq!(order["agent"]["agent"], "chantier", "{order}");
    let work = of("work").expect("some work");
    assert_ne!(work["title"], "");
    assert!(work["lines"][0]["verb"].is_string(), "{work}");
    let mine = of("mine").expect("a message of the human");
    let picture = mine["images"][0]["url"].as_str().expect("a picture");
    assert!(picture.starts_with("/api/images/execution/"), "{picture}");
    assert!(of("theirs").is_some());
    assert_eq!(page["agent"]["place"]["agent"], "lot-6");
    let crew = page["crew"].as_array().expect("crew");
    assert!(crew.is_empty());
}

#[tokio::test]
async fn an_agent_of_another_task_is_not_opened_nor_written_to() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = page(&site, &pass, "lot-6").await;
    let elsewhere = path.replace("t-vague", "t-dates");
    let unknown = path.replace("lot-6", "nobody");
    for path in [elsewhere, unknown] {
        assert_eq!(site.read(&path, &pass).await.refusal().0, 404, "{path}");
        assert_eq!(
            site.read(&format!("{path}?full=true"), &pass)
                .await
                .refusal()
                .0,
            404
        );
        let body = json!({ "key": "k", "text": "Hello" });
        let reply = site.write(&format!("{path}/messages"), &pass, body).await;
        assert_eq!(reply.refusal().0, 404, "{path}");
    }
}

#[tokio::test]
async fn a_message_reaches_the_agent_once() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = page(&site, &pass, "lot-6").await;
    let body = json!({ "key": "same", "text": "Keep it short, please" });
    for _ in 0..2 {
        let to = format!("{path}/messages");
        let reply = site.write(&to, &pass, body.clone()).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
    }
    let page = site.read(&path, &pass).await.json();
    assert_eq!(page["thread"]["can_write"], true);
    let blocks = page["thread"]["blocks"].as_array().expect("blocks");
    let said = |block: &&Value| block["text"] == "Keep it short, please";
    assert_eq!(blocks.iter().filter(said).count(), 1);
}

#[tokio::test]
async fn an_agent_that_has_finished_is_written_to_like_the_others() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let over = (crew(&site, &pass).await.into_iter())
        .find(|row| row["state"] == "done" && row["place"]["agent"].is_string())
        .expect("a finished agent");
    let id = over["place"]["agent"].as_str().expect("its name");
    let path = page(&site, &pass, id).await;
    let page = site.read(&path, &pass).await.json();
    assert_eq!(page["thread"]["busy"], false);
    assert_eq!(page["thread"]["can_write"], true);
    let body = json!({ "key": "one more", "text": "And the footer too" });
    let reply = site.write(&format!("{path}/messages"), &pass, body).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.json());
}

#[tokio::test]
async fn the_recent_agent_view_is_revalidated_after_pairing_and_matches_a_short_history() {
    let site = Site::new();
    let pass = site.phone("Phone").await;
    let path = page(&site, &pass, "lot-6").await;
    let first = site.read(&path, &pass).await;
    let timing = first.headers["server-timing"].to_str().unwrap();
    assert!(timing.contains("transcript;dur=") && timing.contains("gateway;dur="));
    let tag = first.headers[header::ETAG].to_str().unwrap();
    let request = |cookie| with(get(LAN, &path, cookie), header::IF_NONE_MATCH, tag);
    let same = send(&site.lan, request(&pass)).await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    assert!(same.body.is_empty());
    assert_eq!(
        send(&site.lan, request("")).await.status,
        StatusCode::UNAUTHORIZED
    );
    let full = site
        .read(&format!("{path}?full=true&lang=en"), &pass)
        .await
        .json();
    assert_eq!(full["thread"]["cut"], false);
    assert_eq!(full["thread"]["blocks"], first.json()["thread"]["blocks"]);
}
