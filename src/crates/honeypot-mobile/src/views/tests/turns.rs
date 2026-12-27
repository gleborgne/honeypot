//! What "Handle all" goes through, and what the screens say of a task that waits or stopped.

use super::*;

fn list<'a>(view: &'a Value, name: &str) -> &'a Vec<Value> {
    view[name].as_array().unwrap_or_else(|| panic!("no {name}"))
}

fn ids<'a>(rows: &'a [Value], name: &str) -> Vec<&'a str> {
    rows.iter().filter_map(|row| row[name].as_str()).collect()
}

#[tokio::test]
async fn every_task_that_waits_for_the_human_has_its_turn() {
    let phone = Phone::on(MockClient::new()).await;
    let board = phone.read("/api/board").await;
    let turns = list(&board, "turns");
    let held: Vec<_> = (turns.iter())
        .filter(|turn| turn["holds"] == true)
        .collect();
    let yours = (list(&board, "groups").iter())
        .find(|group| group["kind"] == "your_turn")
        .expect("tasks of the human");
    for task in ids(list(yours, "rows"), "id") {
        assert!(held.iter().any(|turn| turn["task"] == task), "{task}");
    }
    // Each one is a request that can be opened, or a task that stopped.
    let (requests, stopped) = (list(&board, "requests"), list(&board, "stopped"));
    assert_eq!(turns.len(), requests.len() + stopped.len());
    assert_eq!(ids(turns, "request"), ids(requests, "id"));
    let without: Vec<_> = (turns.iter())
        .filter(|turn| turn["request"].is_null())
        .map(|turn| turn["task"].as_str().unwrap())
        .collect();
    assert_eq!(without, ids(stopped, "task"));
    // What holds up nothing comes last.
    let aside = turns.iter().skip_while(|turn| turn["holds"] == true);
    assert!(aside.clone().count() > 0);
    assert!(aside.into_iter().all(|turn| turn["holds"] == false));
}

#[tokio::test]
async fn a_task_that_was_cut_short_goes_on_and_a_failed_one_is_only_read() {
    let phone = Phone::on(MockClient::new()).await;
    let board = phone.read("/api/board").await;
    let card = |task: &str| {
        let mut stopped = list(&board, "stopped").iter();
        stopped.find(|card| card["task"] == task).expect("stopped")
    };
    assert_eq!(card("t-sync")["kind"], "interrupted");
    assert_eq!(card("t-sync")["can_resume"], true);
    assert_eq!(card("t-perf")["kind"], "failed");
    assert_eq!(card("t-perf")["can_resume"], false);
    let resume = json!({
        "action": "resume",
        "confirmed": false,
        "execution": card("t-sync")["execution"],
    });
    phone.write("/api/tasks/t-sync/control", resume).await;
}

#[tokio::test]
async fn the_thread_and_the_request_say_the_same_of_what_waits() {
    let phone = Phone::on(MockClient::new()).await;
    for (task, request) in [
        ("t-theme", "req-diff"),
        ("t-dates", "req-perm"),
        ("t-cache", "req-failure"),
        ("t-schema", "req-plan"),
    ] {
        let thread = phone.read(&format!("/api/tasks/{task}/thread")).await;
        let asked = (list(&thread, "blocks").iter())
            .find(|block| block["type"] == "ask" && block["request"] == request)
            .unwrap_or_else(|| panic!("{task} asks"));
        let view = phone.read(&format!("/api/requests/{request}")).await;
        assert_eq!(asked["text"], view["card"]["sentence"], "{task}");
    }
}

#[tokio::test]
async fn a_long_command_is_said_in_words_and_its_reason_once() {
    let phone = Phone::on(MockClient::new()).await;
    let view = phone.read("/api/requests/req-perm").await;
    let part = &view["permission"];
    assert_eq!(
        part["says"],
        "Runs 12 commands in a row, in the folder “api-events”."
    );
    let acts = list(part, "acts");
    assert_eq!(acts.len(), 2);
    assert!(acts[0].as_str().unwrap().starts_with("psql "), "{acts:?}");
    assert!(part["command"].as_str().unwrap().contains("grep -rn"));
    assert_eq!(view["text"], "", "the sentence above says it");
}

#[tokio::test]
async fn a_failed_step_says_what_each_answer_does() {
    let phone = Phone::on(MockClient::new()).await;
    let view = phone.read("/api/requests/req-failure").await;
    for choice in list(&view, "choices") {
        assert!(choice["explains"].is_string(), "{choice}");
    }
}

#[tokio::test]
async fn work_to_correct_has_no_full_bar_and_offers_what_blocks_as_words() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-theme").await;
    let measure = &task["stands"]["measure"];
    let segments = list(measure, "segments");
    assert_eq!(segments.last().expect("a bar"), "added", "{segments:?}");
    let words = measure["words"].as_str().expect("words");
    assert!(words.contains("fix"), "{words}");
    let view = phone.read(REVIEW).await;
    let blocking = view["review"]["blocking"].as_str().expect("what blocks");
    let verdict = view["review"]["verdict"].as_str().expect("a verdict");
    assert!(verdict.contains(blocking));
}

#[tokio::test]
async fn the_page_of_a_task_says_it_is_stuck_when_the_board_does() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-quota").await;
    assert_eq!(task["circles"]["title"], "No progress");
    let reason = task["circles"]["reason"].as_str().expect("why");
    assert!(reason.contains("25 min"), "{reason}");
}

#[tokio::test]
async fn a_task_without_credit_promises_nothing_and_offers_no_resume() {
    let phone = Phone::on(MockClient::new()).await;
    let task = phone.read("/api/tasks/t-docs").await;
    let sentence = task["stands"]["sentence"].as_str().expect("a sentence");
    assert!(sentence.contains("credit") && sentence.contains("Try again"));
    assert!(!sentence.to_lowercase().contains("quota"), "{sentence}");
    assert_eq!(task["can_resume"], false);
}
