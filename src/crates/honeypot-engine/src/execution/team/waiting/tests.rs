//! Tests of the waits: whose end goes to whom, and only once.

use std::sync::Arc;

use super::*;
use crate::execution::team::Ending;

impl Team {
    async fn wait_for(&self, ids: Vec<AgentId>) -> Result<Waited, ToolError> {
        let watch = self.watch(ids)?;
        watch.ready().await;
        Ok(watch.take())
    }
}

fn id(name: &str) -> AgentId {
    AgentId::from(name)
}

/// A team whose agents work; `?` at the end of a name: the parent can do without it.
fn team(names: &[&str]) -> Arc<Team> {
    let team = Team::default();
    for name in names {
        let task = tokio::spawn(async {}).abort_handle();
        team.add(
            id(name.trim_end_matches('?')),
            None,
            Arc::new(Ending::new()),
            task,
            false,
            name.ends_with('?'),
        );
    }
    Arc::new(team)
}

fn fails(team: &Team, name: &str) {
    team.publish(
        &id(name),
        SubAgentResult::failed(id(name), name.to_owned(), "boom".to_owned()),
    );
}

fn succeeds(team: &Team, name: &str) {
    let mut result = SubAgentResult::failed(id(name), name.to_owned(), String::new());
    (result.succeeded, result.error) = (true, None);
    team.publish(&id(name), result);
}

fn names(results: &[SubAgentResult]) -> Vec<&str> {
    results.iter().map(|r| r.name.as_str()).collect()
}

#[tokio::test]
async fn the_failure_of_another_agent_cuts_a_wait_short() {
    let team = team(&["a", "b", "c?"]);
    let waiting = tokio::spawn({
        let team = Arc::clone(&team);
        async move { team.wait_for(vec![id("a")]).await }
    });
    tokio::task::yield_now().await;
    // It can do without this one.
    fails(&team, "c");
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    fails(&team, "b");
    let waited = waiting.await.unwrap().unwrap();
    assert!(waited.results.is_empty());
    assert_eq!(names(&waited.failed), ["b"]);

    // Told once: the next wait goes to its end, and what is left comes with the wake-up.
    succeeds(&team, "a");
    let waited = team.wait_for(vec![id("a")]).await.unwrap();
    assert_eq!(names(&waited.results), ["a"]);
    assert!(waited.failed.is_empty());
    assert_eq!(names(&team.take_untold()), ["c"]);
}

#[tokio::test]
async fn an_agent_waited_for_is_not_the_bad_news_of_another_wait() {
    let team = team(&["a", "b"]);
    let wait = |name: &'static str| {
        let team = Arc::clone(&team);
        tokio::spawn(async move { team.wait_for(vec![id(name)]).await })
    };
    let (a, b) = (wait("a"), wait("b"));
    tokio::task::yield_now().await;
    fails(&team, "b");
    let waited = b.await.unwrap().unwrap();
    assert_eq!(names(&waited.results), ["b"]);
    tokio::task::yield_now().await;
    assert!(!a.is_finished());
    succeeds(&team, "a");
    assert_eq!(names(&a.await.unwrap().unwrap().results), ["a"]);
    assert!(!team.has_untold());
}

#[tokio::test]
async fn a_failure_nobody_read_comes_back() {
    let team = team(&["a", "b"]);
    let waiting = tokio::spawn({
        let team = Arc::clone(&team);
        async move { team.wait_for(vec![id("b")]).await }
    });
    tokio::task::yield_now().await;
    waiting.abort();
    assert!(waiting.await.unwrap_err().is_cancelled());
    fails(&team, "b");
    assert!(team.has_failures());
    assert!(team.wait_for(vec![id("x")]).await.is_err());
    assert_eq!(
        names(&team.wait_for(vec![id("a")]).await.unwrap().failed),
        ["b"]
    );
}

#[tokio::test]
async fn a_wait_cut_after_it_saw_a_failure_takes_nothing() {
    let team = team(&["a", "b"]);
    let watch = team.watch(vec![id("a")]).unwrap();
    fails(&team, "b");
    watch.ready().await;
    drop(watch);
    assert!(team.has_failures());
}

#[tokio::test]
async fn the_news_of_one_wait_ends_the_others() {
    let team = team(&["a", "b"]);
    let watch = team.watch(vec![id("a")]).unwrap();
    team.cut_waits();
    watch.ready().await;
    let waited = watch.take();
    assert!(waited.results.is_empty() && waited.failed.is_empty());
    // A later one is not concerned.
    let later = team.watch(vec![id("a")]).unwrap();
    let limit = std::time::Duration::from_millis(50);
    assert!(tokio::time::timeout(limit, later.ready()).await.is_err());
}
