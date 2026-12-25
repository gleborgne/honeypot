//! What a run is called says nothing of what it is.

use super::*;

/// The name of the run of a reviewer is not taken: a recipe of the human may have it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_recipe_with_the_name_of_the_review_has_its_batches() {
    let env = Env::new();
    let recipe = TEAM.replace("name: team", "name: agent-review");
    std::fs::write(env.root.join("orchestrations/agent-review.yaml"), recipe).unwrap();
    let s = start(&env, false).await;
    let path = format!("/projects/{PROJECT}/tasks/{}/executions", s.task);
    let body = json!({ "orchestration": "agent-review" });
    let run = s.service.post(&path, body).await;
    let lead = s.puppets.wait("lead", 1).await;
    lead.writes("src/cache.rs");
    ends(&lead, "I changed 14 pages.").await;
    let entry = s.entries(1).await.remove(0);
    assert!(
        entry.to_string().contains(run["id"].as_str().unwrap()),
        "{entry}"
    );
    s.service.shutdown();
}
