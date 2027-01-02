//! What the performance traces say of an agent that waited for the human.

use honeypot_trace::{Cause, Limits, Tracer, TurnEnd, What};

use super::*;

/// The words of the human are no cost of HoneyPot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_after_a_long_wait_is_not_counted_as_written_by_honeypot() {
    let http = HttpHarness::default();
    http.script("asker", |a: Agent| async move {
        if a.resume.is_none() {
            a.tool("ask_human", json!({"question": "Pick a color"}))
                .await;
        }
        "done".to_owned()
    });
    let traces = tempfile::tempdir().unwrap();
    let tracer = Tracer::open(traces.path(), Limits::default()).unwrap();
    let (harness, given) = (http.clone(), tracer.clone());
    let limits = SchedulerLimits::default().with_long_wait_after(Duration::from_millis(100));
    let build = move |layout, _: &crate::common::Router, _| {
        let mut harnesses = HarnessRegistry::new();
        harnesses.register(HarnessKind::Fake, Arc::new(harness));
        let config = EngineConfig::new(layout, harnesses)
            .with_scheduler(SchedulerHandle::new(limits))
            .with_mcp("127.0.0.1:0".parse().unwrap())
            .with_tracer(given);
        Engine::try_new(config).unwrap()
    };
    let f = Fixture::custom_no_repos(&[("asker", "")], &[("ask", ASK)], build);
    let mut rx = f.engine.subscribe();
    let handle = f.start("ask", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    tokio::time::timeout(TIMEOUT, async {
        while !http.sessions().first().is_some_and(|s| s.stopped) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("agent parked in time");
    let text = "zebra ".repeat(1000);
    f.engine
        .answer_human(&id, &request, HumanAnswer::Reply { text })
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    tracer.flush();

    let lines = honeypot_trace::read(traces.path(), None).unwrap().lines;
    let turns: Vec<_> = lines
        .iter()
        .filter_map(|line| match &line.what {
            What::Turn(work) => Some(work),
            _ => None,
        })
        .collect();
    assert_eq!(turns.len(), 2, "{lines:?}");
    assert_eq!(turns[0].end, Some(TurnEnd::Parked));
    assert_eq!(turns[1].causes, [Cause::Answer].into());
    assert!(turns[1].prompt_bytes > 6000, "{:?}", turns[1]);
    assert!((1..1000).contains(&turns[1].own_bytes), "{:?}", turns[1]);
    assert!(!serde_json::to_string(&lines).unwrap().contains("zebra"));
}
