//! What the performance traces say of the logbook and its notes.

use super::*;

/// The performance traces say when the summary followed the work, and why it did not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_upkeep_of_the_summary_is_traced() {
    use honeypot_trace::{NoteEnd, What};

    let env = Env::no_repo();
    let s = start_with(&env, true, |config| config.traces = true).await;
    s.lead.writes("src/cache.rs");
    ends(&s.lead, "The pages are in a cache.").await;
    s.puppets.wait(JOB, 0).await.answers(&note("A cache."));
    s.noted(0).await;
    s.no_budget().await;
    s.write("Now the fonts.").await;
    let lead = answering(&s, "Now the fonts.").await;
    lead.writes("src/fonts.rs");
    ends(&lead, "The fonts are done.").await;
    s.entries(2).await;
    s.still(2).await;
    s.service.shutdown();

    let lines = honeypot_trace::read(&env.layout.traces_dir(), None)
        .unwrap()
        .lines;
    let mut notes = lines.iter().filter_map(|line| match &line.what {
        What::Note {
            end,
            late_ms,
            asked,
            source_bytes,
            ..
        } => Some((
            end.clone(),
            late_ms.is_some(),
            *asked,
            source_bytes.is_some(),
        )),
        _ => None,
    });
    assert_eq!(notes.next(), Some((NoteEnd::Saved, true, false, true)));
    let none = NoteEnd::None("budget".to_owned());
    assert_eq!(notes.next(), Some((none, true, false, false)));
    assert_eq!(notes.next(), None);
    let count = |wanted: fn(&What) -> bool| lines.iter().filter(|l| wanted(&l.what)).count();
    assert_eq!(count(|w| matches!(w, What::Batch { .. })), 2);
    assert!(lines.iter().any(|l| {
        matches!(&l.what, What::Concierge { work, outcome, .. } if work == "note" && outcome == "finished")
            && l.task.as_deref() == Some(s.task.as_str())
    }));
    let of_api = |w: &What| matches!(w, What::Calls { name, .. } if name.contains("/logbook"));
    assert!(lines.iter().any(|l| of_api(&l.what)), "{lines:?}");
    // By route: an id in a name would make one line per task.
    let named = |w: &What| matches!(w, What::Calls { name, .. } if name.contains(&s.task));
    assert!(!lines.iter().any(|l| named(&l.what)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_corrected_by_the_human_is_traced_without_its_words() {
    use honeypot_trace::What;

    let env = Env::no_repo();
    let s = start_with(&env, true, |config| config.traces = true).await;
    let batch = s.first_batch().await;
    let path = s.path(&format!("logbook/{batch}"));
    let mine = json!({ "done": ["Zebra."], "now": "Ready." });
    let (status, _) = s.service.call(Method::PUT, &path, Some(mine)).await;
    assert_eq!(status, StatusCode::OK);
    s.service.shutdown();

    let dir = env.layout.traces_dir();
    let lines = honeypot_trace::read(&dir, None).unwrap().lines;
    let corrected = What::Corrected {
        batch: batch.to_string(),
    };
    assert_eq!(lines.iter().filter(|l| l.what == corrected).count(), 1);
    assert!(!serde_json::to_string(&lines).unwrap().contains("Zebra"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_is_traced_without_the_debug_mode() {
    let env = Env::no_repo();
    env.start().shutdown();
    assert!(!env.layout.traces_dir().exists());
}
