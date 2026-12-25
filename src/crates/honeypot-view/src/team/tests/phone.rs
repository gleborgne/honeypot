//! The agents of the team on the phone, in both languages.

use honeypot_client::BoardClient;

use super::*;
use crate::board::{Scene, sentence};

/// The title of each group, then its agents: name and words.
fn drawn(groups: &[AgentGroup]) -> Vec<(Option<&str>, Vec<[&str; 2]>)> {
    (groups.iter())
        .map(|group| {
            let agents = group.agents.iter().map(|a| [&*a.name, &*a.words]);
            (group.title.as_deref(), agents.collect())
        })
        .collect()
}

#[test]
fn a_team_at_work_is_three_groups() {
    let view = view("team");
    let [fr, en] = both(|| team_groups(&view));
    let works = vec![
        ["Écran", "Écrit la recherche. 1 fait sur 5"],
        ["Service", "Lance les tests. 2 faits sur 6"],
    ];
    let texts = "42 textes, en français et en anglais. Reste : rien.";
    assert_eq!(
        drawn(&fr),
        [
            (Some("Au travail"), works),
            (
                Some("Attend"),
                vec![["Superviseur", "Attend Écran et Service"]]
            ),
            (Some("A fini"), vec![["Textes", texts]]),
        ]
    );
    let titles: Vec<_> = en.iter().filter_map(|g| g.title.as_deref()).collect();
    assert_eq!(titles, ["At work", "Waiting", "Finished"]);
    let screen = &fr[0].agents[0];
    assert_eq!(screen.time.as_deref(), Some("34 min"));
    assert!(screen.open.contains("Écran"), "{}", screen.open);
    assert!(screen.spoken.contains(&screen.words), "{}", screen.spoken);
}

#[test]
fn a_failed_agent_is_shown_among_the_others() {
    let view = view("team-failed");
    let [fr, en] = both(|| team_groups(&view));
    let [group] = &*fr else {
        panic!("one list: {fr:?}")
    };
    assert_eq!(group.title, None);
    let names: Vec<&str> = group.agents.iter().map(|a| &*a.name).collect();
    assert_eq!(names, ["Écran", "Service", "Superviseur", "Textes"]);
    let service = &group.agents[1];
    assert_eq!(service.state, AgentState::Failed);
    assert_eq!(service.words, "A échoué. 2 faits sur 6");
    assert_eq!(group.agents[3].words, "A fini. Reste : rien.");
    assert_eq!(en[0].agents[1].words, "Failed. 2 of 6 done");
}

/// The list of the phone and the Board of the PC read the same function: each state of a team
/// that waits for the human says the words of the request.
#[test]
fn the_lists_say_what_the_team_asks() {
    for (name, fr, en) in [
        ("team-proposal", "Lancer 3 agents ?", "Start 3 agents?"),
        ("team-failed", "Service", "Service"),
        ("team-supervisor", "superviseur", "supervisor"),
        ("team-versions", "versions", "versions"),
    ] {
        let client = scene(name);
        let task = client.board_task(&story()).unwrap();
        let inbox = client.inbox().unwrap();
        let said = both(|| {
            let scene = Scene {
                tasks: std::slice::from_ref(&task),
                cards: &[],
                inbox: &inbox,
                now: jiff::Timestamp::now(),
            };
            let board = scene.board(None);
            let row = board.find(&task.id).expect("the task");
            let decision = row.decision.as_ref().expect(name);
            let asked = team_sentence(&task, decision).expect(name);
            let card = sentence(row, &scene).whole();
            assert!(card.contains(&asked), "{name}: {card} / {asked}");
            card
        });
        for (card, words) in said.iter().zip([fr, en]) {
            assert!(card.contains(words), "{name}: {card}");
        }
    }
}
