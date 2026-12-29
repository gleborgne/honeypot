//! Asking for a review: the button, the window, and the box of the launch.

use honeypot_client::ClientResult;
use honeypot_core::HarnessKind;
use honeypot_core::roles::RoleModel;

use super::*;
use crate::style::AppIcon;

fn button(shown: &Shown) -> [Option<AskButton>; 2] {
    both(|| ask_button(&shown.task, Some(&shown.offer), shown.gate()))
}

fn opus() -> RoleModel {
    RoleModel {
        model: Some("opus".into()),
        ..sonnet()
    }
}

fn sonnet() -> RoleModel {
    RoleModel {
        harness: HarnessKind::Claude,
        model: Some("sonnet".into()),
        effort: None,
    }
}

#[test]
fn a_review_is_offered_once_for_each_work() {
    let shown = Shown::new("agent-review-ask");
    let [fr, en] = button(&shown).map(Option::unwrap);
    assert_eq!(
        (fr.label.as_str(), fr.icon),
        ("Demander une revue", AppIcon::AskReview)
    );
    assert_eq!(en.label, "Ask for a review");
    assert_eq!((fr.again, fr.problem), (None, None));
    for screen in [
        "agent-review-running",
        "agent-review-done",
        "agent-review-nothing",
    ] {
        assert_eq!(button(&Shown::new(screen)), [None, None], "{screen}");
    }
    let [fr, en] = button(&Shown::new("agent-review-failed")).map(Option::unwrap);
    assert_eq!(fr.label, "Relancer la revue");
    assert_eq!(en.label, "Start the review again");
    let again = fr.again.unwrap();
    assert_eq!(again.scope, ReviewScope::All);
    assert!(!again.readers.is_empty());
}

/// "Again" is on the agent that failed, also on a model the human named; when its account is gone,
/// the window opens.
#[test]
fn a_review_starts_again_on_the_agent_that_failed() {
    let mut shown = Shown::new("agent-review-failed");
    let on = |shown: &mut Shown, agent: RoleModel| {
        let review = shown.task.agent_review.as_mut().unwrap();
        review.readers[0].agent = agent;
        let [_, en] = button(shown).map(Option::unwrap);
        assert_eq!(en.label, "Start the review again");
        en.again
    };
    assert_eq!(on(&mut shown, sonnet()).unwrap().readers, [sonnet()]);
    let named = RoleModel {
        model: Some("named-by-hand".into()),
        ..sonnet()
    };
    assert!(on(&mut shown, named.clone()).is_some());
    let gone = RoleModel {
        harness: HarnessKind::Opencode,
        ..named
    };
    assert_eq!(on(&mut shown, gone), None);
}

/// Nobody can review: the button stays, and says why.
#[test]
fn a_refusal_the_human_can_lift_is_said() {
    let mut shown = Shown::new("agent-review-ask");
    shown.offer.refused = Some("no_reviewer".into());
    let words = button(&shown).map(|button| button.unwrap().problem.unwrap());
    assert!(words.iter().all(|w| w.ends_with('.')), "{words:?}");
    assert_ne!(words[0], words[1]);
    for code in ["agent_working", "nothing_to_review", "task_closed"] {
        shown.offer.refused = Some(code.into());
        assert_eq!(button(&shown), [None, None], "{code}");
    }
    assert_eq!(ask_button(&shown.task, None, shown.gate()), None);
}

#[test]
fn the_window_says_what_is_read_and_what_it_costs() {
    let shown = Shown::new("agent-review-ask");
    let window = |form: &AskForm| both(|| ask(&shown.task, &shown.offer, form));
    let mut form = AskForm::default();
    let [fr, en] = window(&form);
    assert_eq!(
        fr.lead,
        "Un second agent lit ta demande et le code changé. Il ne voit pas la conversation de \
         Dev. Il ne change aucun fichier."
    );
    assert!(en.lead.contains("Dev"), "{}", en.lead);
    assert_eq!(fr.readers, [opus()]);
    let scopes: Vec<_> = fr
        .scopes
        .iter()
        .map(|s| (s.title.as_str(), s.detail.as_str(), s.chosen))
        .collect();
    assert_eq!(
        scopes,
        [
            ("Toute la tâche", "12 fichiers", true),
            ("Seulement le dernier lot", "4 fichiers", false)
        ]
    );
    let spaced = |text: &str| text.replace(['\u{a0}', '\u{202f}'], " ");
    assert_eq!(
        spaced(&fr.cost),
        "Tes 6 dernières revues : 40 000 à 90 000 tokens."
    );
    assert!(en.cost.contains("40,000 to 90,000 tokens"), "{}", en.cost);

    // Another model was never tried.
    form.readers = vec![sonnet()];
    form.scope = ReviewScope::LastBatch;
    let [fr, en] = window(&form);
    assert_eq!(fr.readers, [sonnet()]);
    assert_eq!(
        (fr.cost.as_str(), en.cost.as_str()),
        ("Coût : inconnu", "Cost: unknown")
    );
    assert!(fr.scopes[1].chosen && !fr.scopes[0].chosen);
    let chosen: Vec<_> = fr
        .models
        .iter()
        .filter(|m| m.chosen)
        .map(|m| &m.name)
        .collect();
    assert_eq!(chosen, ["Claude, Sonnet"]);
}

/// What starts is what the window shows, also when the last batch picked before is gone.
#[test]
fn the_scope_that_starts_is_the_one_shown() {
    let mut shown = Shown::new("agent-review-ask");
    let form = AskForm {
        scope: ReviewScope::LastBatch,
        ..AskForm::default()
    };
    // As many files as the whole task, and other changes in them.
    shown.offer.files.last_batch = Some(shown.offer.files.all);
    let window = ask(&shown.task, &shown.offer, &form);
    assert_eq!(window.scopes.len(), 2);
    assert!(window.scopes[1].chosen);
    assert_eq!(window.form, form);

    shown.offer.files.last_batch = None;
    let window = ask(&shown.task, &shown.offer, &form);
    assert_eq!(window.scopes.len(), 1);
    assert!(window.scopes[0].chosen);
    assert_eq!(window.form.scope, ReviewScope::All);
}

#[test]
fn a_model_that_cannot_work_is_said() {
    let shown = Shown::new("agent-review-fallback");
    let form = AskForm::default();
    let [fr, en] = both(|| ask(&shown.task, &shown.offer, &form));
    assert!(fr.fallback.unwrap().contains("Codex"));
    assert!(en.fallback.unwrap().contains("Codex"));
    assert_eq!(fr.cost, "Coût : inconnu");
    let by_hand = AskForm {
        readers: vec![sonnet()],
        ..AskForm::default()
    };
    assert_eq!(ask(&shown.task, &shown.offer, &by_hand).fallback, None);
}

#[test]
fn the_box_of_the_launch_says_who_and_how_much() -> ClientResult<()> {
    let shown = Shown::new("agent-review-ask");
    let option = shown
        .client
        .review_at_launch(shown.task.project().unwrap())?;
    let [fr, en] = both(|| at_launch(option.as_ref(), None).unwrap());
    assert_eq!(fr.label, "Demander une revue à la fin");
    assert_eq!(en.label, "Ask for a review at the end");
    assert_eq!((fr.ticked, fr.cost), (false, None));
    assert_eq!(fr.model.as_deref(), Some("Claude, Opus"));
    let ticked = at_launch(option.as_ref(), Some(true)).unwrap();
    assert!(ticked.ticked && ticked.cost.is_some());

    // What leaves is what the box shows, touched or not.
    let mut option = option.unwrap();
    assert_eq!(launch_answer(Some(&option), None), Some(false));
    option.on = true;
    assert_eq!(launch_answer(Some(&option), None), Some(true));
    assert_eq!(launch_answer(Some(&option), Some(false)), Some(false));
    assert_eq!(launch_answer(None, Some(true)), None);

    // Nobody can review: the box says so and stays empty.
    option.who.reviewer = None;
    let nobody = at_launch(Some(&option), Some(true)).unwrap();
    assert!(!nobody.ticked && nobody.problem.is_some());
    assert_eq!(launch_answer(Some(&option), Some(true)), None);
    assert_eq!(at_launch(None, Some(true)), None);
    Ok(())
}

#[test]
fn several_agents_are_chosen_up_to_a_limit() {
    let shown = Shown::new("agent-review-ask");
    let window = |form: &AskForm| ask(&shown.task, &shown.offer, form);
    let mut form = AskForm::default();
    let alone = window(&form);
    // The one that is offered next brings another program.
    let next = alone.next.unwrap();
    assert_ne!(next.harness, HarnessKind::Claude);
    form.readers = vec![opus(), next];
    let [fr, en] = both(|| window(&form));
    assert_eq!(fr.readers.len(), 2);
    assert!(fr.lead.contains("chacun"), "{}", fr.lead);
    assert_ne!(fr.lead, en.lead);
    assert!(fr.cost.contains("2 agents") || fr.cost == "Coût : inconnu");
    form.readers = vec![sonnet(); honeypot_core::agent_review::MAX_READERS];
    assert_eq!(window(&form).next, None);
}

/// Two reviewers: who says what is named, and the ones still at work too.
#[test]
fn each_of_several_reviewers_is_named() {
    let mut shown = Shown::new("agent-review-done");
    let review = shown.task.agent_review.as_mut().unwrap();
    let mut other = review.readers[0].clone();
    other.execution = "other".into();
    other.agent = sonnet();
    other.state = AgentReviewState::Done;
    other.summary = Some("Nothing breaks.".into());
    review.readers.push(other);
    review.remarks[0].by = Some("other".into());
    let task = shown.task.clone();
    let review = task.agent_review.as_deref().unwrap();
    let said = opinion(&task, review, None, &Ticks::of(review, None));
    assert!(
        said.by.contains("Claude Opus + Claude Sonnet"),
        "{}",
        said.by
    );
    let summary = said.summary.unwrap();
    assert!(summary.contains("Claude Sonnet"), "{summary}");
    assert!(summary.contains("Nothing breaks."), "{summary}");
    assert_eq!(said.remarks[0].by.as_deref(), Some("Claude Sonnet"));

    let review = shown.task.agent_review.as_mut().unwrap();
    review.state = AgentReviewState::Running;
    review.readers[0].state = AgentReviewState::Running;
    let review = shown.task.agent_review.as_deref().unwrap();
    let now = running(review, None, review.started_at);
    assert_eq!(now.readers.len(), 2);
}
