//! Groups of projects: the tree, and the tasks linked to a group.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A second project, next to the one of the example root folder.
const OTHER: &str = "other";

async fn service(env: &Env) -> Running {
    let dir = env.root.join("projects").join(OTHER);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.yaml"), "name: Other\n").unwrap();
    let service = Running::start(env.config());
    for id in [PROJECT, OTHER] {
        service.post("/projects", json!({ "id": id })).await;
    }
    service
}

async fn new_group(service: &Running, body: Value) -> String {
    let made = service.post("/groups", body).await;
    made["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tree_is_arranged_and_survives_a_restart() {
    let env = Env::no_repo();
    let service = service(&env).await;
    let work = new_group(&service, json!({ "name": " Work ", "projects": [PROJECT] })).await;
    let shop = new_group(&service, json!({ "name": "Shop", "parent": work })).await;
    let place = json!({ "group": shop });
    let path = format!("/projects/{OTHER}/place");
    let (status, tree) = service.call(Method::PUT, &path, Some(place)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tree["groups"][&work]["name"], "Work");
    assert_eq!(tree["groups"][&shop]["parent"], work.as_str());
    assert_eq!(tree["placed"], json!({ PROJECT: work, OTHER: shop }));

    // Refusals: a group inside itself, an empty name, a group nobody knows.
    let refused = async |method: Method, path: String, body: Value| {
        let (_, answer) = service.call(method, &path, Some(body)).await;
        answer["error"]["code"].as_str().unwrap().to_owned()
    };
    let inside = json!({ "group": shop });
    let at = format!("/groups/{work}/place");
    assert_eq!(refused(Method::PUT, at, inside).await, "group_cycle");
    let at = format!("/groups/{work}");
    let empty = json!({ "name": "  " });
    assert_eq!(refused(Method::PATCH, at, empty).await, "empty_name");
    let at = format!("/projects/{OTHER}/place");
    let ghost = json!({ "group": "ghost" });
    assert_eq!(refused(Method::PUT, at, ghost).await, "unknown_group");

    let renamed = json!({ "name": "Store" });
    let path = format!("/groups/{shop}");
    service.call(Method::PATCH, &path, Some(renamed)).await;
    let before = service.get("/groups").await;
    service.shutdown();
    let service = Running::start(env.config());
    let after = service.get("/groups").await;
    assert_eq!(after, before);
    assert_eq!(after["groups"][&shop]["name"], "Store");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_linked_to_a_group_covers_its_projects() {
    let env = Env::no_repo();
    let service = service(&env).await;
    let shop = new_group(&service, json!({ "name": "Shop" })).await;
    let body = json!({ "title": "Everywhere", "groups": [shop] });
    let task = service.post("/tasks", body).await;
    let at = format!("/tasks/{}", task["id"].as_str().unwrap());
    assert_eq!(task["groups"], json!([shop]));
    assert_eq!(
        (&task["project"], &task["projects"]),
        (&Value::Null, &json!([]))
    );

    // An empty group gives nothing to work on.
    let run = json!({ "orchestration": "fake-flow" });
    let runs = format!("{at}/executions");
    let (_, refused) = service.call(Method::POST, &runs, Some(run)).await;
    assert_eq!(refused["error"]["code"], "project_required");

    // The group fills up: the task follows, and the lists of the projects show it.
    let place = json!({ "group": shop });
    for id in [OTHER, PROJECT] {
        let path = format!("/projects/{id}/place");
        service.call(Method::PUT, &path, Some(place.clone())).await;
    }
    let view = service.get(&at).await;
    assert_eq!(view["projects"].as_array().unwrap().len(), 2);
    assert_eq!(view["own_projects"], json!([]));
    let listed = service.get(&format!("/projects/{OTHER}/tasks")).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);

    // Undoing the group leaves the task on the same projects, and can be taken back.
    let path = format!("/groups/{shop}");
    let (status, removed) = service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::OK);
    let alone = service.get(&at).await;
    assert_eq!(alone["groups"], json!([]));
    assert_eq!(alone["own_projects"], view["projects"]);
    assert_eq!(service.get("/groups").await["groups"], json!({}));
    service.post("/groups/restore", removed.clone()).await;
    let back = service.get(&at).await;
    assert_eq!(back["groups"], json!([shop]));
    assert_eq!(back["own_projects"], json!([]));
    assert_eq!(back["projects"], view["projects"]);
    let (status, _) = service
        .call(Method::POST, "/groups/restore", Some(removed))
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // A task can be linked to a group and to a project, which is then the main one.
    let links = json!({ "projects": [PROJECT], "groups": [shop] });
    let path = format!("{at}/projects");
    let (_, view) = service.call(Method::PUT, &path, Some(links)).await;
    assert_eq!(view["project"], PROJECT);
    let links = json!({ "projects": [], "groups": ["ghost"] });
    let (_, refused) = service.call(Method::PUT, &path, Some(links)).await;
    assert_eq!(refused["error"]["code"], "unknown_group");
}
