//! Tests of the waits: whose end goes to whom, and only once.

use std::sync::Arc;

use super::*;
use crate::execution::team::{EARLY_NEWS_DELAY, Ending, Needs};

impl Team {
    async fn wait_for(&self, ids: Vec<AgentId>) -> Result<Waited, ToolError> {
        let watch = self.watch(ids, Until::All)?;
        watch.ready().await;
        Ok(watch.take())
    }
}

fn id(name: &str) -> AgentId {
    AgentId::from(name)
}

/// A team whose agents work; `?` at the end of a name: the parent can do without it; `!`: it wants
/// its result early.
fn team(names: &[&str]) -> Arc<Team> {
    let team = Team::default();
    for name in names {
        let task = tokio::spawn(async {}).abort_handle();
        team.add(
            id(name.trim_end_matches(['?', '!'])),
            None,
            Arc::new(Ending::new()),
            task,
            false,
            Needs {
                optional: name.ends_with('?'),
                early: name.ends_with('!'),
                worker: false,
            },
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
    let watch = team.watch(vec![id("a")], Until::All).unwrap();
    fails(&team, "b");
    watch.ready().await;
    drop(watch);
    assert!(team.has_failures());
}

#[tokio::test]
async fn the_news_of_one_wait_ends_the_others() {
    let team = team(&["a", "b"]);
    let watch = team.watch(vec![id("a")], Until::All).unwrap();
    team.cut_waits();
    watch.ready().await;
    let waited = watch.take();
    assert!(waited.results.is_empty() && waited.failed.is_empty());
    // Neither does one that was on its way with them. A later one is not concerned.
    let limit = Duration::from_millis(50);
    let together = team.watch(vec![id("a")], Until::All).unwrap();
    assert!(tokio::time::timeout(limit, together.ready()).await.is_ok());
    tokio::time::sleep(TOGETHER).await;
    let later = team.watch(vec![id("a")], Until::All).unwrap();
    assert!(tokio::time::timeout(limit, later.ready()).await.is_err());
}

#[tokio::test]
async fn waiting_for_any_gives_each_result_once_in_the_order_of_the_ends() {
    let team = team(&["a", "b", "c"]);
    let any = || team.watch(vec![id("a"), id("b"), id("c")], Until::Any);
    let first = any().unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(50), first.ready())
            .await
            .is_err()
    );
    succeeds(&team, "c");
    tokio::time::sleep(Duration::from_millis(20)).await;
    fails(&team, "a");
    first.ready().await;
    let waited = first.take();
    assert_eq!(names(&waited.results), ["c"]);
    assert_eq!(waited.remaining, [id("a"), id("b")]);
    drop(first);

    // The failure of an agent waited for is its result, not the bad news of another one.
    let (second, third) = (any().unwrap(), any().unwrap());
    second.ready().await;
    let waited = second.take();
    assert_eq!(names(&waited.results), ["a"]);
    assert!(waited.failed.is_empty());
    succeeds(&team, "b");
    assert_eq!(names(&second.take().results), ["b"]);
    // Everything went to other waits: this one ends too.
    third.ready().await;
    let waited = third.take();
    assert!(waited.results.is_empty() && waited.remaining.is_empty());
    assert!(any().is_err());
}

#[tokio::test]
async fn a_result_wanted_early_is_told_a_moment_after_the_first_end() {
    let team = team(&["a!", "b!", "c"]);
    succeeds(&team, "c");
    assert_eq!(team.early_news_at(), None);
    let before = Instant::now();
    succeeds(&team, "a");
    let after = Instant::now();
    tokio::time::sleep(Duration::from_millis(20)).await;
    succeeds(&team, "b");
    let told = team.early_news_at().unwrap() - EARLY_NEWS_DELAY;
    assert!(before <= told && told <= after);
    // A call of `wait_agent` takes it.
    let watch = team.watch(vec![id("a"), id("b")], Until::All).unwrap();
    assert_eq!(team.early_news_at(), None);
    watch.take();
    drop(watch);
    assert_eq!(team.early_news_at(), None);
}
