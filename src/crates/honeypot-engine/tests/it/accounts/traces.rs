//! What the performance traces say when another account takes over.

use honeypot_trace::{Cause, Limits, Line, Tracer, What};

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_that_cannot_start_is_traced_and_its_wait_is_told_once() {
    let traces = tempfile::tempdir().unwrap();
    let tracer = Tracer::open(traces.path(), Limits::default()).unwrap();
    let given = tracer.clone();
    let build = move |layout, router: &crate::common::Router, _| {
        let mut harnesses = honeypot_engine::HarnessRegistry::new();
        harnesses.register_bridged(HarnessKind::Fake, Arc::new(router.clone()));
        let config = honeypot_engine::EngineConfig::new(layout, harnesses);
        honeypot_engine::Engine::new(config.with_tracer(given))
    };
    let f = Fixture::custom_no_repos(&[("dev", "")], &[("work", WORK_STEP)], build);
    f.router.script("dev", EMPTY);
    let lost = "{ turns: [{ events: [{ type: message, text: Done. }] }], lost_sessions: true }";
    f.router.script("dev", lost);
    let host = Arc::new(Accounts::default());
    f.engine.set_account_host(host.clone());
    host.auto.store(true, Ordering::SeqCst);
    host.follows.store(true, Ordering::SeqCst);
    let handle = f.start("work", WorkspaceMode::CurrentBranch);
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    tracer.flush();

    let lines = honeypot_trace::read(traces.path(), None).unwrap().lines;
    let sessions: Vec<_> = lines
        .iter()
        .filter_map(|line| match &line.what {
            What::Session(s) => Some((s.failed, s.resumed, s.handover)),
            _ => None,
        })
        .collect();
    let (first, refused, new) = (
        (false, false, false),
        (true, true, false),
        (false, false, true),
    );
    assert_eq!(sessions, [first, refused, new], "{lines:?}");
    let last = lines.iter().rev().find_map(|line| match &line.what {
        What::Turn(work) => Some(work),
        _ => None,
    });
    let last = last.unwrap();
    assert!(last.causes.contains(&Cause::Account), "{last:?}");
    // The news of the change of account is said with what was told before.
    assert!(last.own_bytes == 0 && last.again_bytes > 0, "{last:?}");
    let ready = |line: &&Line| line.what == What::Prepared { failed: false };
    assert_eq!(lines.iter().filter(ready).count(), 1);
}
