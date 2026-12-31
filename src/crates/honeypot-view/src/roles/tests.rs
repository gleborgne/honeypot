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

/// Every harness that can do the work, whether an agent file names it or not.
#[test]
fn a_role_offers_the_harnesses_that_can_do_its_work() {
    let mut view = view("settings-roles");
    let page = roles_page(&view);
    for row in &page.rows {
        assert_eq!(row.harnesses[0], HarnessKind::Claude);
        assert!(!row.harnesses.contains(&HarnessKind::Acp));
    }
    let antigravity = HarnessKind::Antigravity;
    assert!(page.rows[0].harnesses.contains(&antigravity));
    assert!(!page.rows[3].harnesses.contains(&antigravity));
    // A choice of before stays in the list.
    view.roles[3].choice = Some(RoleModel {
        harness: antigravity,
        model: None,
        effort: None,
    });
    assert!(roles_page(&view).rows[3].harnesses.contains(&antigravity));
}

/// A model no agent runs on any more is still the choice.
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
    assert_eq!(fr.choice, Some(old));
    assert!(fr.label.contains(&fr.value), "{}", fr.label);
}

#[test]
fn a_choice_made_during_another_is_sent_after_it() {
    use TeamRole::{Chief, Reviewer};
    let view = view("settings-roles");
    let models = &view.models;
    let (first, second) = (Some(models[0].clone()), Some(models[1].clone()));
    let choice = |queue: &RoleQueue, role| queue.shown(&view).role(role).unwrap().choice.clone();
    let mut queue = RoleQueue::default();
    assert_eq!(
        queue.choose(Chief, first.clone()),
        Some((Chief, first.clone()))
    );
    assert_eq!(queue.choose(Reviewer, first.clone()), None);
    assert_eq!(queue.choose(Reviewer, second.clone()), None);
    // Both are on the page, and the page is not read meanwhile.
    assert_eq!(choice(&queue, Chief), first);
    assert_eq!(choice(&queue, Reviewer), second);
    assert!(!queue.read());
    // The last choice of a role is the one sent.
    assert_eq!(queue.finished(), Some((Reviewer, second.clone())));
    // Back to what is on its way: there is nothing more to send.
    assert_eq!(queue.choose(Reviewer, None), None);
    assert_eq!(choice(&queue, Reviewer), None);
    assert_eq!(queue.choose(Reviewer, second.clone()), None);
    assert_eq!(queue.finished(), None);
    assert!(!queue.is_running());
    // Kept or refused, the service says what the choice is.
    assert_eq!(queue.shown(&view), view);
}

#[test]
fn a_choice_made_while_the_roles_are_read_waits() {
    let mut queue = RoleQueue::default();
    assert!(queue.read());
    assert_eq!(queue.choose(TeamRole::Chief, None), None);
    assert_eq!(queue.finished(), Some((TeamRole::Chief, None)));
    assert_eq!(queue.finished(), None);
}

#[test]
fn a_choice_that_cannot_work_says_why() {
    let view = view("agent-review-fallback");
    let [fr, en] = both(|| roles_page(&view).rows[2].fallback.clone().unwrap());
    assert!(fr.contains("Codex") && en.contains("Codex"));
    assert_ne!(fr, en);
}
