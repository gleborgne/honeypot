use std::sync::Arc;

use honeypot_client::board::BoardClient;
use honeypot_client::mock::{MockClient, MockTeam};
use honeypot_client::{DecisionBody, ServiceClient, TeamClient, WhichVersions};
use honeypot_core::projection::{LaneSpan, LaneState, WaitReason};
use honeypot_core::roles::{FallbackReason, RoleFallback, RoleModel, TeamRole};
use honeypot_core::team_view::{LineRange, TeamProposal, TokenRange, VersionAction, VersionsView};
use honeypot_core::{HarnessKind, TaskId, TeamChoice, VersionChoice};

use super::*;
use crate::board::tests::sample::both;

mod phone;

fn story() -> TaskId {
    "t-intervenants".into()
}

fn scene(name: &str) -> MockClient {
    MockClient::new().with_team(MockTeam::of_screen(name).expect(name))
}

fn view(name: &str) -> TeamView {
    scene(name).team(&story(), None).unwrap().expect(name)
}

fn proposal() -> TeamProposal {
    let found = scene("team-proposal").team_proposal(&story());
    found.unwrap().expect("a proposal")
}

fn versions(name: &str) -> VersionsView {
    let which = WhichVersions::Request("req-versions".into());
    scene(name).versions(&story(), &which).unwrap()
}

/// The hours depend on the machine that runs the test, and the day on when it runs: just after
/// midnight, what the demo did a few minutes ago was yesterday.
fn no_hour(text: &str) -> String {
    let words = text.replace(" h ", ":");
    let words = words
        .replace("hier à ", "à ")
        .replace("yesterday at ", "at ");
    let is_hour = |word: &str| word.contains(':') && word.starts_with(|c: char| c.is_ascii_digit());
    let words = words.split(' ').map(|word| {
        let end = word.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':');
        match is_hour(word) {
            true => format!("HH{end}"),
            false => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

#[test]
fn a_plan_offers_its_parts() {
    let offers = both(|| offer(&proposal(), &Picks::new()));
    let [fr, en] = &offers;
    assert_eq!(fr.title, "3 parties du plan peuvent avancer en même temps");
    assert_eq!(en.title, "3 parts of the plan can move at the same time");
    assert_eq!(
        fr.question,
        "Lancer 3 agents ? Chacun travaille dans sa copie du code. Un superviseur (Opus) réunit le tout."
    );
    assert_eq!(fr.start, "Lancer les 3 agents");
    assert_eq!(en.start, "Start the 3 agents");
    let screen = &fr.parts[0];
    assert_eq!((&*screen.name, &*screen.model), ("Écran", "Sonnet"));
    assert_eq!(
        screen.work.as_deref(),
        Some("Liste, recherche et fiche d'un intervenant")
    );
    assert_eq!(
        screen.detail,
        "Étapes 2, 3 et 5. Fichiers prévus : src/Speakers.tsx, src/Card.tsx"
    );
    assert_eq!(en.parts[1].detail, "Step 1. Planned files: api/speakers.cs");
    assert_eq!(fr.fallback, None);
    // Nothing says why it is not known: not that there was no team before.
    let cost = "Coût : inconnu. Chaque agent relit le projet, donc compte plus qu'avec un seul.";
    assert_eq!(fr.cost, cost);
    assert!(!en.cost.contains("team"), "{}", en.cost);
    let heads = both(offer_head);
    assert_eq!(heads[0].title, "À toi");
    assert_eq!(heads[1].beside.as_deref(), Some("The plan is ready"));
}

#[test]
fn the_offer_says_a_known_cost_and_a_model_that_cannot_run() {
    let mut proposal = proposal();
    proposal.cost = Some(TokenRange {
        low: 40_000,
        high: 120_000,
    });
    let fallback = |role| RoleFallback {
        role,
        wanted: RoleModel {
            harness: HarnessKind::Codex,
            model: None,
            effort: None,
        },
        reason: FallbackReason::NoQuota,
    };
    proposal.fallbacks = vec![fallback(TeamRole::Developer), fallback(TeamRole::SmallJobs)];
    for said in both(|| offer(&proposal, &Picks::new())) {
        assert!(said.cost.contains("120"), "{}", said.cost);
        // Two roles, the same reason: said once.
        let line = said.fallback.expect("a fallback");
        assert_eq!(line.matches("Codex").count(), 1, "{line}");
    }
}

#[test]
fn only_the_models_that_changed_are_sent() {
    let proposal = proposal();
    let picks = Picks::from([
        ("1".to_owned(), "opus".to_owned()),
        ("4".to_owned(), "haiku".to_owned()),
    ]);
    let part = &offer(&proposal, &picks).parts[1];
    assert_eq!(part.model, "Opus");
    let sent = answer(&proposal, &picks, true);
    assert_eq!((sent.start, sent.version), (true, Some(1)));
    assert_eq!(sent.document.as_ref(), Some(&proposal.document));
    assert_eq!(sent.parts.len(), 1);
    assert_eq!(sent.parts[0].id, "1");
    assert!(answer(&proposal, &picks, false).parts.is_empty());
    // Without the list of the harness, the model of the part is the only one.
    let alone = model_choices(part, None);
    assert_eq!(alone.len(), 1);
    assert!(alone[0].on);
}

#[test]
fn a_team_at_work_shows_who_waits_for_whom() {
    let view = view("team");
    let [fr, en] = both(|| timeline(&view));
    let words = |timeline: &Timeline| -> Vec<String> {
        let lanes = timeline.lanes.iter();
        lanes.map(|lane| no_hour(&lane.words)).collect()
    };
    assert_eq!(
        words(&fr),
        [
            "Attend Écran et Service",
            "Écrit la recherche",
            "Lance les tests",
            "A fini à HH"
        ]
    );
    assert_eq!(words(&en)[0], "Waits for Écran and Service");
    assert_eq!(words(&en)[3], "Finished at HH");
    assert_eq!(no_hour(fr.when.as_deref().unwrap()), "Lancée à HH");
    let tips = fr.lanes[1].segments.iter().filter_map(|s| s.tip.clone());
    assert_eq!(tips.collect::<Vec<_>>()[0], "A attendu Service, 6 min");
    assert_eq!(fr.legend.len(), 3);
    assert_eq!(fr.now, Some(NOW_AT));
    assert_eq!(fr.marks.last().unwrap().text, "maintenant");
    assert_eq!(en.marks.last().unwrap().text, "now");
    let [fr, en] = both(|| team_head(&view).unwrap());
    assert_eq!(fr.title, "2 agents au travail");
    assert_eq!(
        fr.beside.as_deref(),
        Some("Écran : 1 fait sur 5. Service : 2 faits sur 6")
    );
    assert_eq!(en.title, "2 agents at work");
    assert!(!fr.asks && fills_the_page(&view) && !has_tab(&view));
}

#[test]
fn every_segment_stays_in_the_row() {
    for name in [
        "team",
        "team-failed",
        "team-supervisor",
        "team-versions",
        "team-over",
    ] {
        let timeline = timeline(&view(name));
        for segment in timeline.lanes.iter().flat_map(|lane| &lane.segments) {
            let inside = 0.0 <= segment.from && segment.from <= segment.to && segment.to <= NOW_AT;
            assert!(inside, "{name}: {segment:?}");
        }
        let marks: Vec<f32> = timeline.marks.iter().map(|mark| mark.at).collect();
        assert!(marks.is_sorted(), "{name}: {marks:?}");
    }
}

#[test]
fn a_team_that_just_started_has_one_hour() {
    let mut view = view("team");
    view.started_at = Some(view.now);
    for member in &mut view.agents {
        member.spans = vec![LaneSpan {
            state: LaneState::Working,
            from: view.now,
            to: None,
        }];
        member.current = None;
    }
    let [fr, en] = both(|| timeline(&view));
    assert_eq!(fr.marks.len(), 1);
    assert_eq!(fr.lanes[1].words, "Travaille");
    view.agents[1].spans.clear();
    assert_eq!(en.lanes[1].words, "Works");
    let [_, en] = both(|| timeline(&view));
    assert_eq!(en.lanes[1].words, "Not started yet");
}

#[test]
fn an_agent_that_failed_has_three_choices() {
    let view = view("team-failed");
    let [fr, en] = both(|| down_cards(&view).remove(0));
    assert_eq!(fr.title, "Service a échoué");
    assert_eq!(
        fr.text,
        "La base de test ne répond pas. Écran continue, Textes a fini. Ce que Service a écrit est gardé dans sa copie."
    );
    let labels = |card: &DownCard| -> Vec<String> {
        let choices = card.choices.iter();
        choices.map(|choice| choice.label.clone()).collect()
    };
    assert_eq!(
        labels(&fr),
        [
            "Relancer Service",
            "Laisser le superviseur décider",
            "Continuer sans lui"
        ]
    );
    assert_eq!(labels(&en)[0], "Restart Service");
    assert_eq!(
        fr.choices[2].does,
        "Sans lui : ses 4 étapes restantes ne seront pas faites."
    );
    let main = |card: &DownCard| {
        let choices = card.choices.iter();
        choices.filter(|c| c.weight == Weight::Main).count()
    };
    assert_eq!(main(&fr), 1);
    let head = team_head(&view).unwrap();
    assert!(head.asks);
    let [fr, _] = both(|| team_head(&view).unwrap());
    assert_eq!(fr.beside.as_deref(), Some("Écran continue"));
    let [fr, _] = both(|| timeline(&view));
    assert_eq!(fr.legend.len(), 4);
    assert!(fr.lanes[2].failed);
    assert_eq!(no_hour(&fr.lanes[2].words), "A échoué à HH");
}

#[test]
fn a_plan_is_offered_on_the_page_of_an_idle_task() {
    let client = scene("team-proposal-idle");
    let mut task = client.board_task(&story()).unwrap();
    let plan = client.team_proposal(&story()).unwrap();
    assert!(plan.is_some());
    // No request holds the task, so the offer does not fill the page.
    let asked = client.inbox().unwrap();
    assert!(!asked.iter().any(|d| d.task == story()));
    assert_eq!(offered(&task), None);
    assert!(is_offered_beside(&task, plan.as_ref()));
    assert!(!is_offered_beside(&task, None));
    task.status = Some(honeypot_core::ExecutionStatus::Running);
    assert!(!is_offered_beside(&task, plan.as_ref()));
    // There the offer is the question of the page.
    let held = scene("team-proposal").board_task(&story()).unwrap();
    assert!(offered(&held).is_some() && !is_offered_beside(&held, plan.as_ref()));
    let mut closed = client.board_task(&story()).unwrap();
    closed.closed_at = Some(view("team").now);
    assert!(!is_offered_beside(&closed, plan.as_ref()));
}

#[test]
fn one_thing_leads_the_page_of_a_task() {
    let client = scene("team-proposal-idle");
    let task = client.board_task(&story()).unwrap();
    let plan = client.team_proposal(&story()).unwrap();
    // The start of the team is the dark button, not "Relaunch".
    let offered = is_offered_beside(&task, plan.as_ref());
    assert_eq!(what_leads(false, offered), Leads::Offer);
    // Without an offer, nothing changes.
    let offered = is_offered_beside(&task, None);
    assert_eq!(what_leads(false, offered), Leads::Head);
    assert_eq!(what_leads(true, offered), Leads::Asked);
    // What holds the task comes before what is only offered.
    assert_eq!(what_leads(true, true), Leads::Asked);
}

#[test]
fn a_low_window_keeps_room_for_the_parts_of_an_offer() {
    assert!(offer_notes_stay(1000.));
    assert!(!offer_notes_stay(700.));
}

#[test]
fn a_team_is_steered_by_its_own_run() {
    use honeypot_core::ExecutionStatus::{Paused, Running, Succeeded};
    let mut team = view("team");
    let run = team.execution.clone();
    let both = |can_pause| Steer::Team {
        run: run.clone(),
        can_pause,
    };
    assert_eq!(steer(&team, &run, Running), both(true));
    // Its own run is paused: the usual actions say how to go on.
    assert_eq!(steer(&team, &run, Paused), Steer::Usual);
    // The human reads an older run of the task: the buttons are still about the team.
    let older = "older".into();
    assert_eq!(steer(&team, &older, Succeeded), both(true));
    assert_eq!(steer(&team, &older, Paused), both(true));
    let now = team.now;
    for member in &mut team.agents {
        member.spans.push(LaneSpan {
            state: LaneState::Waiting {
                reason: WaitReason::Paused,
                on: Vec::new(),
            },
            from: now,
            to: None,
        });
    }
    assert_eq!(steer(&team, &older, Succeeded), both(false));
}

#[test]
fn an_agent_that_waits_does_not_go_on() {
    let waits = |view: &mut TeamView, id: &str, reason| {
        let member = view.agents.iter_mut().find(|m| m.id == id).unwrap();
        // The status of the agent comes later than its wait, or stays "running" for a permission.
        member.status = honeypot_core::AgentRunStatus::Running;
        member.spans.push(LaneSpan {
            state: LaneState::Waiting {
                reason,
                on: Vec::new(),
            },
            from: view.now,
            to: None,
        });
    };
    let mut failed = view("team-failed");
    waits(&mut failed, "dev-2", WaitReason::Permission);
    let [fr, _] = both(|| down_cards(&failed).remove(0));
    assert!(!fr.text.contains("Écran continue"), "{}", fr.text);
    assert!(fr.text.contains("Textes a fini"), "{}", fr.text);
    let [fr, _] = both(|| team_head(&failed).unwrap());
    assert_eq!(fr.beside.as_deref(), Some("Textes a fini"));

    let mut team = view("team");
    waits(&mut team, "dev-2", WaitReason::Permission);
    let [fr, _] = both(|| team_head(&team).unwrap());
    assert_eq!(fr.title, "1 agent au travail");
    waits(&mut team, "dev-3", WaitReason::Quota);
    assert_eq!(team_head(&team), None);
}

#[test]
fn a_supervisor_that_failed_has_two_choices() {
    let view = view("team-supervisor");
    let [fr, en] = both(|| down_cards(&view).remove(0));
    assert_eq!(fr.title, "Le superviseur a échoué");
    assert_eq!(en.title, "The supervisor failed");
    assert_eq!(fr.choices.len(), 2);
    assert_eq!(
        fr.choices[1].does,
        "Sans lui : HoneyPot réunit les copies quand les autres agents ont fini. Il te demande de choisir seulement si deux versions se contredisent."
    );
    assert!(en.choices[1].does.contains("HoneyPot unites the copies"));
    let [fr, _] = both(|| shared_cards(&view).remove(0));
    assert!(fr.detail.ends_with("Les deux versions restent à réunir."));
}

#[test]
fn a_choice_that_was_made_leaves_no_card() {
    let client = scene("team-failed");
    let shown = view("team-failed");
    let (run, card) = (&shown.execution, down_cards(&shown).remove(0));
    client
        .choose_for_agent(
            &story(),
            run,
            &card.agent,
            card.request.as_ref(),
            TeamChoice::Restart,
        )
        .unwrap();
    let view = client.team(&story(), None).unwrap().unwrap();
    assert!(team_page(&view).down.is_empty());
}

#[test]
fn a_file_in_two_copies_can_be_compared() {
    let view = view("team");
    let [fr, en] = both(|| shared_cards(&view).remove(0));
    assert_eq!(fr.path, "src/Speakers.tsx");
    assert_eq!(fr.text, "change dans deux copies\u{a0}: Écran et Service.");
    assert_eq!(
        no_hour(&fr.detail),
        "HoneyPot l'a dit aux deux agents à HH. Le superviseur réunira les deux versions."
    );
    assert_eq!(en.text, "changes in two copies: Écran and Service.");
    let which = fr.compare.expect("two versions").which;
    let read = scene("team").versions(&story(), &which).unwrap();
    let [fr, en] = both(|| comparison(&read, Some(&view), false));
    assert!(fr.settle.is_none());
    assert_eq!(
        fr.read_only.as_deref(),
        Some("Écran et Service travaillent encore : tu peux seulement lire.")
    );
    assert_eq!(
        en.read_only.as_deref(),
        Some("Écran and Service are still at work: you can only read.")
    );
}

#[test]
fn a_file_the_human_settled_says_so() {
    let client = scene("team-versions");
    let request = view("team-versions").versions[0].request.clone();
    client
        .settle_versions(&story(), &request, &VersionAction::Right)
        .unwrap();
    let view = client.team(&story(), None).unwrap().unwrap();
    let [fr, en] = both(|| shared_cards(&view).remove(0));
    assert!(fr.detail.ends_with("Tu as gardé la version de Service."));
    assert!(en.detail.ends_with("You kept the version of Service."));
    let which = fr.compare.expect("two versions").which;
    assert_eq!(which, WhichVersions::Request(request));
    // The supervisor goes on with the answer.
    let [fr, _] = both(|| team_head(&view).expect("a team at work"));
    assert_eq!(fr.title, "1 agent au travail");
    let [fr, _] = both(|| timeline(&view));
    assert_eq!(fr.lanes[0].words, "Travaille");
}

#[test]
fn a_row_says_what_it_opens() {
    let view = view("team");
    let [fr, en] = both(|| timeline(&view));
    let said: Vec<&str> = fr.lanes.iter().map(|lane| &*lane.open).collect();
    assert_eq!(said[1], "Ouvrir la conversation d'Écran");
    assert_eq!(said[2], "Ouvrir la conversation de Service");
    assert_eq!(en.lanes[1].open, "Open the conversation of Écran");
}

#[test]
fn more_than_two_copies_are_counted() {
    let mut view = view("team");
    view.shared[0].file.agents.push("dev-4".into());
    let [fr, en] = both(|| shared_cards(&view).remove(0));
    assert_eq!(fr.text, "change dans 3 copies : Écran, Service et Textes.");
    assert!(en.detail.contains("told the 3 agents"), "{}", en.detail);
    view.shared[0].file.same_copy = true;
    let [fr, _] = both(|| shared_cards(&view).remove(0));
    assert_eq!(fr.compare, None);
}

#[test]
fn two_versions_wait_for_a_choice() {
    let view = view("team-versions");
    let [fr, en] = both(|| versions_card(&view).unwrap());
    assert_eq!(fr.title, "Deux versions de src/Speakers.tsx à départager");
    assert_eq!(
        fr.text,
        "Écran et Service ont changé les mêmes lignes. Le superviseur a besoin de ton choix pour les réunir."
    );
    assert_eq!(en.compare, "Compare");
    // The file has its own card: the other one would say the same.
    assert!(shared_cards(&view).is_empty());
    let read = versions("team-versions");
    let [fr, en] = both(|| comparison(&read, Some(&view), false));
    assert_eq!(fr.left.title, "Version d'Écran");
    assert_eq!(fr.right.title, "Version de Service");
    let added = fr.left.lines.iter().filter(|line| line.added).count();
    assert_eq!(added, 4);
    let settle = fr.settle.expect("a choice");
    assert_eq!(settle.keep[0].label, "Garder la version d'Écran");
    assert_eq!(settle.keep[1].action, VersionAction::Right);
    assert_eq!(
        settle.say.expect("somebody leads").example,
        "Par exemple : le début d'Écran et la fin de Service"
    );
    assert_eq!(settle.unite, None);
    assert_eq!(
        en.settle.unwrap().keep[1].label,
        "Keep the version of Service"
    );
}

#[test]
fn alone_the_human_unites_the_file() {
    let view = view("team-alone");
    let read = versions("team-alone");
    for opened in [false, true] {
        for said in both(|| comparison(&read, Some(&view), opened)) {
            let settle = said.settle.expect("a choice");
            assert_eq!(settle.say, None);
            assert_eq!(settle.unite.unwrap().opened.is_some(), opened);
        }
    }
}

#[test]
fn a_settled_file_says_what_was_chosen() {
    let mut read = versions("team-versions");
    read.can_choose = false;
    let say = VersionChoice::Say {
        text: "le tri".into(),
    };
    let united = VersionChoice::United { blob: "b".into() };
    let cases = [
        (VersionChoice::Left, "Tu as gardé la version d'Écran."),
        (VersionChoice::Right, "Tu as gardé la version de Service."),
        (say, "Tu as dit au superviseur : « le tri »"),
        (united, "Tu as réuni les deux versions."),
    ];
    for (choice, words) in cases {
        read.choice = Some(choice);
        let [fr, _] = both(|| comparison(&read, None, false));
        assert_eq!(fr.read_only.as_deref(), Some(words));
    }
}

#[test]
fn a_side_without_text_says_why() {
    let mut read = versions("team-versions");
    read.left.text = None;
    read.right.binary = true;
    for said in both(|| comparison(&read, None, false)) {
        assert!(said.left.note.is_some() && said.right.note.is_some());
        assert!(said.left.lines.is_empty());
    }
}

#[test]
fn the_added_lines_are_marked_whatever_the_order_of_their_ranges() {
    let mut read = versions("team-versions");
    read.left.text = Some((1..=12).map(|n| format!("{n}\n")).collect());
    let range = |from, to| LineRange { from, to };
    // Out of order, one inside another, one that is empty, one after the end.
    read.left.added = vec![
        range(9, 9),
        range(2, 5),
        range(3, 3),
        range(8, 7),
        range(12, 40),
    ];
    let told = ReadVersions::new(read).comparison(None, false);
    let lines = told.left.lines.iter().filter(|line| line.added);
    let added: Vec<&str> = lines.map(|line| &*line.text).collect();
    assert_eq!(added, ["2", "3", "4", "5", "9", "12"]);
    // The last of those of the same width.
    assert_eq!(told.left.widest, Some(11));
}

/// Every range was read for every line: such a file took minutes.
#[test]
fn a_long_file_with_many_changes_is_read_at_once() {
    const CHANGES: u32 = 60_000;
    let mut read = versions("team-versions");
    read.left.text = Some("x\n".repeat(2 * CHANGES as usize));
    read.left.added = (0..CHANGES)
        .map(|n| LineRange {
            from: 2 * n + 1,
            to: 2 * n + 1,
        })
        .collect();
    let read = ReadVersions::new(read);
    let told = read.comparison(None, false);
    let added = told.left.lines.iter().filter(|line| line.added).count();
    assert_eq!(added, CHANGES as usize);
    assert!(told.left.lines[0].added && !told.left.lines[1].added);
    // The screen asks at each draw: the lines are those already worked out.
    let again = read.comparison(None, true);
    assert!(Arc::ptr_eq(&told.left.lines, &again.left.lines));
}

#[test]
fn a_finished_agent_gives_its_work_back() {
    let view = view("team");
    let [fr, en] = both(|| hand_backs(&view).remove(0));
    assert_eq!(fr.title, "Ce que Textes a rendu");
    assert_eq!(en.title, "What Textes gave back");
    let labels: Vec<&str> = fr.lines.iter().map(|line| &*line.label).collect();
    assert_eq!(labels, ["Fait", "Reste", "Risque"]);
    assert_eq!(fr.lines[1].text, ["Rien."]);
    assert_eq!(
        fr.files.as_deref(),
        Some("2 fichiers, observés par HoneyPot")
    );
}

#[test]
fn a_team_that_is_over_leaves_its_page() {
    let view = view("team-over");
    assert!(has_tab(&view) && !fills_the_page(&view));
    assert_eq!(team_head(&view), None);
    let [fr, _] = both(|| team_page(&view));
    assert_eq!(fr.timeline.now, None);
    let when = fr.timeline.when.unwrap();
    assert_eq!(no_hour(&when), "Lancée à HH, finie à HH");
    assert_eq!(fr.hand_backs.len(), 3);
    assert_eq!(fr.hand_backs[0].title, "Ce qu'Écran a rendu");
}

#[test]
fn the_requests_of_a_team_are_recognised_in_each_language() {
    for name in ["team-failed", "team-supervisor", "team-versions"] {
        // The service asks in one language, the app reads in the other.
        let asked = both(|| {
            let inbox = scene(name).inbox().unwrap();
            let mut own = inbox.into_iter().filter(|d| d.task == story());
            own.next().expect(name).body
        });
        let read = asked.map(|body| team_ask(&body).expect(name));
        assert_eq!(read[0], read[1]);
        let [fr, _] = both(|| read[0].sentence());
        let words = match name {
            "team-failed" => "Service a échoué. Que faire ?",
            "team-supervisor" => "Le superviseur a échoué. Que faire ?",
            _ => "Deux versions à départager",
        };
        assert_eq!(fr, words);
    }
    let other = DecisionBody::Question {
        text: "Deux versions de l'API ?".into(),
        options: Vec::new(),
    };
    assert_eq!(team_ask(&other), None);
    let step = DecisionBody::StepFailure {
        agent: None,
        error: "Service s'est arrêté : rien".into(),
    };
    assert_eq!(team_ask(&step), None);
}

#[test]
fn the_queue_says_two_versions_like_the_page_of_the_team() {
    let inbox = scene("team-versions").inbox().unwrap();
    let mut own = inbox.into_iter().filter(|d| d.task == story());
    let decision = own.next().unwrap();
    let [fr, en] = both(|| versions_asked(&decision).unwrap());
    let card = both(|| versions_card(&view("team-versions")).unwrap());
    assert_eq!([&fr.title, &en.title], [&card[0].title, &card[1].title]);
    assert_eq!(
        (fr.which, fr.kept),
        (card[0].which.clone(), card[0].kept.clone())
    );
    let mut other = decision;
    other.body = DecisionBody::Question {
        text: "Deux versions de l'API ?".into(),
        options: Vec::new(),
    };
    assert_eq!(versions_asked(&other), None);
}

#[test]
fn a_file_of_three_agents_lets_the_human_pick_the_two_versions() {
    let client = scene("team-three");
    let view = client.team(&story(), None).unwrap().unwrap();
    let shared = shared_cards(&view);
    let which = shared[0].compare.as_ref().unwrap().which.clone();
    let read = |which: &WhichVersions| {
        let versions = client.versions(&story(), which).unwrap();
        comparison(&versions, Some(&view), false)
    };
    let labels = |side: &Side| -> Vec<String> {
        side.instead
            .iter()
            .map(|other| other.label.clone())
            .collect()
    };
    let first = read(&which);
    assert_eq!(
        (labels(&first.left).len(), labels(&first.right).len()),
        (1, 1)
    );
    let third = labels(&first.left)[0].clone();
    // In the place of the right one: the left one stays, and the other comes back as a choice.
    let then = read(&first.right.instead[0].which);
    assert_eq!(
        (&then.left.title, &then.right.title),
        (&first.left.title, &third)
    );
    assert_eq!(labels(&then.right), [first.right.title]);
    // Two agents: nothing else to show.
    let client = scene("team");
    let view = client.team(&story(), None).unwrap().unwrap();
    let which = shared_cards(&view)[0]
        .compare
        .as_ref()
        .unwrap()
        .which
        .clone();
    let versions = client.versions(&story(), &which).unwrap();
    assert!(
        comparison(&versions, Some(&view), false)
            .left
            .instead
            .is_empty()
    );
}
