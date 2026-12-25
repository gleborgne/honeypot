//! The page of the roles, in French and in English.

use honeypot_client::RolesClient;
use honeypot_client::mock::{MockAgentReview, MockClient};
use honeypot_core::HarnessKind;

use super::*;
use crate::board::tests::sample::both;

fn view(screen: &str) -> RolesView {
    let case = MockAgentReview::of_screen(screen).unwrap();
    let client = MockClient::new().with_agent_review(case);
    client.roles().unwrap().unwrap()
}

#[test]
fn each_role_says_its_model_and_the_advice() {
    let view = view("settings-roles");
    let [fr, en] = both(|| roles_page(&view));
    assert_eq!((fr.title.as_str(), en.title.as_str()), ("Équipe", "Team"));
    let rows: Vec<_> = fr
        .rows
        .iter()
        .map(|r| (r.name.as_str(), r.value.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("Superviseur", "Comme l'agent"),
            ("Développeurs", "Comme l'agent"),
            ("Relecteur", "Comme l'agent"),
            ("Petits travaux", "Claude, Haiku"),
        ]
    );
    let reviewer = &fr.rows[2];
    assert_eq!(reviewer.detail, "Lit le code, sans rien changer.");
    assert!(reviewer.recommended.as_ref().unwrap().contains("Opus"));
    assert_eq!(en.rows[2].value, "Like the agent");
    assert!(fr.rows.iter().all(|row| row.fallback.is_none()));
}

/// One line is chosen, "like the agent" is the first, and a small job takes no big model it
/// cannot use.
#[test]
fn the_choices_of_a_role() {
    let view = view("settings-roles");
    for row in roles_page(&view).rows {
        assert_eq!(row.choices[0].model, None);
        assert_eq!(row.choices.iter().filter(|c| c.chosen).count(), 1);
        let suits = |c: &RoleChoice| c.model.as_ref().is_none_or(|m| m.suits(row.role));
        assert!(row.choices.iter().all(suits));
    }
}

/// A model no agent runs on any more is still the choice, and stays in the list.
#[test]
fn a_model_nobody_offers_is_still_shown() {
    let mut view = view("settings-roles");
    let old = RoleModel {
        harness: HarnessKind::Codex,
        model: Some("gpt-4".into()),
        effort: Some("high".into()),
    };
    view.roles[1].choice = Some(old.clone());
    let [fr, en] = both(|| roles_page(&view).rows[1].clone());
    assert!(fr.value.starts_with("Codex, GPT-4, "), "{}", fr.value);
    assert_ne!(fr.value, en.value);
    assert!(
        fr.choices
            .iter()
            .any(|c| c.chosen && c.model.as_ref() == Some(&old))
    );
}

#[test]
fn a_choice_that_cannot_work_says_why() {
    let view = view("agent-review-fallback");
    let [fr, en] = both(|| roles_page(&view).rows[2].fallback.clone().unwrap());
    assert!(fr.contains("Codex") && en.contains("Codex"));
    assert_ne!(fr, en);
}
