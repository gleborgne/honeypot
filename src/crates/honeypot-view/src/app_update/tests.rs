use honeypot_client::app_update::StoppedTask;
use honeypot_core::ExecutionId;

use super::*;

fn now() -> Timestamp {
    "2026-12-30T10:00:00Z".parse().unwrap()
}

fn agent(name: &str, state: HeldAgentState, minutes: i64) -> HeldAgent {
    HeldAgent {
        name: name.into(),
        state,
        since: Some(now() - jiff::SignedDuration::from_mins(minutes)),
    }
}

fn run(title: &str, agents: Vec<HeldAgent>) -> HeldRun {
    HeldRun {
        execution: ExecutionId::from(title),
        task: Some(TaskId::from(title)),
        title: title.into(),
        at_rest: !agents.iter().any(|a| a.state == HeldAgentState::Working),
        waits_for_human: (agents.iter()).any(|a| a.state == HeldAgentState::WaitsForHuman),
        starts_step_again: false,
        agents,
    }
}

fn three() -> HoldState {
    HoldState {
        held: true,
        runs: vec![
            run(
                "Export",
                vec![agent("factures", HeldAgentState::WaitsForHuman, 5)],
            ),
            run("Badge", vec![agent("connexion", HeldAgentState::AtRest, 1)]),
            run("Audit", vec![agent("audit", HeldAgentState::Working, 4)]),
        ],
        ..HoldState::default()
    }
}

fn waiting(hold: HoldState) -> AppUpdate {
    honeypot_i18n::set_locale("fr");
    AppUpdate {
        stage: Stage::Waiting,
        hold: Some(hold),
        ..AppUpdate::new("0.2.0", Way::ByItself)
    }
}

#[test]
fn the_band_names_each_agent_those_at_work_first() {
    let update = waiting(three());
    let words: Vec<String> = (lines(update.hold.as_ref().unwrap(), true).iter())
        .map(|l| format!("{} / {} / {}", l.agent, l.what, l.words(now())))
        .collect();
    assert_eq!(
        words,
        [
            "audit / Audit / Finit son action, depuis 4 min",
            "connexion / Badge / Prêt, reprendra après",
            "factures / Export / Attend ta réponse, ne bloque pas",
        ]
    );
    let title = update.waiting_title();
    assert_eq!(title, "Mise à jour dès que 1 agent a fini son action");
}

#[test]
fn a_run_between_two_agents_still_works() {
    let mut run = run("Audit", vec![agent("audit", HeldAgentState::AtRest, 1)]);
    run.at_rest = false;
    run.starts_step_again = true;
    let mut bare = run.clone();
    bare.agents.clear();
    let hold = HoldState {
        runs: vec![run, bare],
        chats: 1,
        ..HoldState::default()
    };
    let lines = lines(&hold, true);
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(Line::works), "{lines:?}");
}

#[test]
fn the_question_says_what_is_lost() {
    let (title, text) = waiting(three()).cut_question(now());
    assert_eq!(title, "Couper audit et mettre à jour ?");
    assert!(
        text.contains("il y a 4 min") && text.contains("reprendra tout seul"),
        "{text}"
    );

    let mut hold = three();
    hold.runs[2].starts_step_again = true;
    hold.runs
        .push(run("Tri", vec![agent("tri", HeldAgentState::Working, 9)]));
    hold.chats = 1;
    let (title, text) = waiting(hold).cut_question(now());
    assert_eq!(title, "Couper 2 agents et mettre à jour ?");
    assert!(text.contains("« Audit »"), "{text}");
    assert!(!text.contains("« Tri »"), "{text}");
    assert!(text.contains("conversation"), "{text}");
}

#[test]
fn the_cards_say_what_the_update_does_to_them() {
    let update = waiting(three());
    let word = |task: &str| update.on_card(&TaskId::from(task));
    assert_eq!(word("Audit"), Some(("finit son action".into(), None)));
    assert_eq!(word("Badge").unwrap().0, "en pause");
    assert_eq!(word("Export"), None, "it is still the turn of the human");
    assert_eq!(word("Other"), None);
}

#[test]
fn the_return_tells_who_went_on() {
    let task = |title: &str| StoppedTask {
        task: TaskId::from(title),
        title: title.into(),
    };
    let mut update = waiting(three());
    update.ending = Some((
        Ending::Updated,
        LastUpdate {
            resumed: 2,
            waiting: vec![task("Export")],
            stopped: vec![],
        },
    ));
    let (title, text) = update.ending_words().unwrap();
    assert_eq!(title, "HoneyPot est à jour : 0.2.0");
    assert_eq!(
        text,
        "2 agents ont repris leur travail. « Export » attend toujours ta réponse."
    );
    update.ending = Some((
        Ending::Failed {
            detail: String::new(),
        },
        LastUpdate::default(),
    ));
    let (_, text) = update.ending_words().unwrap();
    assert_eq!(text, "Tu gardes la version 0.2.0.");
}

#[test]
fn the_chip_is_quiet_until_there_is_something_to_do() {
    let mut update = waiting(HoldState::default());
    assert_eq!(update.chip(false), None, "no offer");
    update.offer = Some(Offer {
        version: "0.3.0".into(),
        news: vec![],
        page: String::new(),
    });
    assert_eq!(update.chip(true), None, "the band says it");
    assert!(update.chip(false).is_some());
    update.stage = Stage::Downloading { done: 1, total: 2 };
    assert_eq!(update.chip(false), None);
    assert!(update.status().contains("50 %"), "{}", update.status());
    update.stage = Stage::Ready { command: None };
    assert_eq!(update.chip(true).as_deref(), Some("Mise à jour prête"));
}
