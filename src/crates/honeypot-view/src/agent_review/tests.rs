//! Each state of the review of the demo, in French and in English.

use honeypot_client::api::is_final;
use honeypot_client::board::BoardTask;
use honeypot_client::mock::{MockAgentReview, MockClient};
use honeypot_client::{
    AgentReviewClient, BoardClient, Decision, RemarkAction, ReviewOffer, RolesClient, ServiceClient,
};
use honeypot_core::agent_review::ReviewScope;
use honeypot_core::{KanbanColumn, TaskId};
use jiff::Timestamp;

use super::*;
use crate::board::tests::sample::both;
use crate::board::{Group, Row, Scene, phone as board_phone, sentence, task_head};
use crate::thread::{AgentState, add_reviewer, agent_groups};

mod gestures;
mod its_gate;
mod no_gate;
mod phone;
mod refusing;
mod starting;

struct Shown {
    client: MockClient,
    task: BoardTask,
    inbox: Vec<Decision>,
    offer: ReviewOffer,
    now: Timestamp,
}

impl Shown {
    fn new(screen: &str) -> Self {
        let case = MockAgentReview::of_screen(screen).unwrap();
        Self::of(MockClient::new().with_agent_review(case))
    }

    fn of(client: MockClient) -> Self {
        let id = TaskId::from("t-intervenants");
        Self {
            task: client.board_task(&id).unwrap(),
            inbox: client.inbox().unwrap(),
            offer: client.review_offer(&id).unwrap().unwrap(),
            now: Timestamp::now(),
            client,
        }
    }

    fn gate(&self) -> Option<&RequestId> {
        gate(&self.task, self.inbox.iter())
    }

    fn on<T>(&self, tell: impl Fn(&Row, &Scene<'_>) -> T) -> T {
        let scene = Scene {
            tasks: std::slice::from_ref(&self.task),
            cards: &[],
            inbox: &self.inbox,
            now: self.now,
        };
        let board = scene.board(None);
        tell(board.find(&self.task.id).expect("the task"), &scene)
    }

    /// What the card of the board says, which every other place must say too.
    fn says(&self) -> [String; 2] {
        both(|| {
            self.on(|row, scene| {
                let card = sentence(row, scene).whole();
                if told(&self.task, row.decision.as_ref()).is_some() {
                    assert_eq!(card, row.sentence, "the list and the card");
                }
                card
            })
        })
    }

    fn group(&self) -> Group {
        self.on(|row, _| row.group)
    }

    /// The title of the head, and what is beside it.
    fn head(&self) -> [(String, String); 2] {
        both(|| {
            self.on(|row, scene| {
                let head = task_head(row, scene);
                (head.title, head.beside.unwrap_or_default())
            })
        })
    }

    fn pane(&self, ticks: Option<&Ticks>) -> Option<ReviewPane> {
        let files = Some(&self.offer.files);
        review_pane(&self.task, self.gate(), files, ticks, self.now)
    }

    fn opinion(&self, ticks: Option<&Ticks>) -> Opinion {
        match self.pane(ticks) {
            Some(ReviewPane::Opinion(opinion)) => *opinion,
            other => panic!("{other:?}"),
        }
    }

    fn review(&self) -> &AgentReview {
        current(&self.task).unwrap()
    }
}

fn pair(fr: &str, en: &str) -> [String; 2] {
    [fr.to_owned(), en.to_owned()]
}

#[test]
fn each_state_has_one_phrase() {
    let says = |screen| Shown::new(screen).says();
    assert_eq!(
        says("agent-review-running"),
        pair("Revue en cours, Relecteur", "Review in progress, Reviewer")
    );
    assert_eq!(
        says("agent-review-done"),
        pair(
            "À relire, 3 remarques de la revue",
            "To review, 3 remarks from the reviewer"
        )
    );
    assert_eq!(
        says("agent-review-nothing"),
        pair(
            "À relire, revue sans remarque",
            "To review, no remark from the reviewer"
        )
    );
    assert_eq!(
        says("agent-review-failed"),
        pair(
            "À relire, la revue a échoué",
            "To review, the agent's review failed"
        )
    );
}

/// Only the reviewer works: the human waits for nothing and is asked nothing.
#[test]
fn the_task_is_yours_again_once_the_reviewer_is_done() {
    assert_eq!(Shown::new("agent-review-running").group(), Group::Moving);
    let running = Shown::new("agent-review-running");
    assert!(running.on(|row, _| row.decision.is_none()));
    let at_work = both(|| running.on(board_phone::agents_at_work));
    let words = at_work.map(|rows| {
        assert_eq!(rows.len(), 1);
        (rows[0].name.clone(), rows[0].does.clone())
    });
    assert_eq!(
        words,
        [
            ("Relecteur".into(), "Lit le code changé, 3 min".into()),
            ("Reviewer".into(), "Reads the changed code, 3 min".into())
        ]
    );
    for screen in [
        "agent-review-ask",
        "agent-review-done",
        "agent-review-nothing",
        "agent-review-failed",
    ] {
        assert_eq!(Shown::new(screen).group(), Group::YourTurn, "{screen}");
    }
}

#[test]
fn the_head_says_who_is_done() {
    let [(fr, beside), (en, beside_en)] = Shown::new("agent-review-ask").head();
    assert_eq!((fr.as_str(), en.as_str()), ("À relire", "To review"));
    assert!(beside.contains("Dev a fini "), "{beside}");
    assert!(beside_en.contains("Dev finished "), "{beside_en}");

    let [fr, en] = Shown::new("agent-review-running").head();
    assert_eq!(fr.0, "Revue en cours");
    assert!(fr.1.ends_with("Relecteur, 3 min"), "{}", fr.1);
    assert!(en.1.ends_with("Reviewer, 3 min"), "{}", en.1);

    let [fr, en] = Shown::new("agent-review-done").head();
    assert!(
        fr.1.ends_with("Dev et l'agent relecteur ont fini"),
        "{}",
        fr.1
    );
    assert!(en.1.ends_with("Dev and the reviewer are done"), "{}", en.1);

    let failed = Shown::new("agent-review-failed");
    assert!(failed.on(|row, scene| task_head(row, scene).alert));
    let [fr, en] = failed.head();
    assert!(fr.1.contains("La revue a échoué : "), "{}", fr.1);
    assert!(en.1.contains("The review failed: "), "{}", en.1);
    assert_eq!(failed.pane(None), Some(ReviewPane::Failed));
}

/// The rows of the agents: the reviewer started last, it comes before those that worked.
#[test]
fn the_reviewer_is_the_first_of_the_agents() {
    let row = |screen: &str| {
        let shown = Shown::new(screen);
        let runs = shown.client.task_agents(&shown.task.id).unwrap();
        let thread = shown.client.thread(&shown.task.id).unwrap();
        both(|| {
            let mut groups = agent_groups(&runs, &thread, shown.now);
            add_reviewer(&mut groups, &shown.task, shown.now);
            let rows: Vec<_> = groups.iter().flat_map(|g| &g.rows).collect();
            assert_eq!(rows.len(), 2);
            assert_eq!(groups[0].count, 2);
            assert!(rows[0].reviewer && !rows[1].reviewer);
            assert_eq!(rows[1].state, AgentState::Done);
            let row = rows[0];
            (
                row.title.clone(),
                row.state,
                row.line.clone(),
                row.age.clone(),
            )
        })
    };
    let [fr, en] = row("agent-review-running");
    let reads = |name: &str, line: &str| {
        (
            name.into(),
            AgentState::Working,
            line.into(),
            "3 min".into(),
        )
    };
    assert_eq!(fr, reads("Relecteur", "Lit le code changé"));
    assert_eq!(en, reads("Reviewer", "Reads the changed code"));
    let [fr, _] = row("agent-review-failed");
    assert_eq!((fr.1, fr.2.as_str()), (AgentState::Failed, "A échoué"));
    let [fr, _] = row("agent-review-done");
    assert_eq!(
        (fr.1, fr.2.as_str(), fr.3.as_str()),
        (AgentState::Done, "", "6 min")
    );
}

#[test]
fn a_running_review_says_what_it_reads() {
    let shown = Shown::new("agent-review-running");
    let [fr, en] = both(|| match shown.pane(None) {
        Some(ReviewPane::Running(running)) => running,
        other => panic!("{other:?}"),
    });
    assert_eq!(
        fr.text,
        "Le relecteur lit ta demande et les 12 fichiers changés. Il ne change rien. \
         Tu peux relire sans l'attendre."
    );
    assert_eq!(fr.since.as_deref(), Some("depuis 3 min"));
    assert_eq!(en.since.as_deref(), Some("for 3 min"));
    assert!(en.text.contains("12 changed files"), "{}", en.text);
}

/// Once stopped, the task is as if nobody had asked.
#[test]
fn a_stopped_review_leaves_nothing() {
    let shown = Shown::new("agent-review-running");
    let review = &shown.review().execution;
    let stopped = shown.client.stop_agent_review(&shown.task.id, review);
    stopped.unwrap();
    let shown = Shown::of(shown.client);
    assert_eq!(shown.pane(None), None);
    assert_eq!(shown.group(), Group::YourTurn);
    let button = ask_button(&shown.task, Some(&shown.offer), shown.gate()).unwrap();
    assert_eq!(button.again, None);
    let asked = Shown::new("agent-review-ask");
    assert_eq!(shown.says(), asked.says());
}

/// The work was accepted while remarks were left: they are history, the task is over.
#[test]
fn an_accepted_task_forgets_its_remarks() {
    let mut shown = Shown::new("agent-review-done");
    shown.inbox.clear();
    shown.task.status = Some(honeypot_core::ExecutionStatus::Succeeded);
    assert!(is_final(shown.task.status.unwrap()));
    shown.task.column = KanbanColumn::Done;
    assert_eq!(shown.pane(None), None);
    let [fr, _] = shown.says();
    assert!(!fr.contains("remarque"), "{fr}");
    // An execution without a human step ends with its remarks to read.
    shown.task.column = KanbanColumn::ToReview;
    assert_eq!(shown.group(), Group::YourTurn);
    assert!(shown.opinion(None).actions.is_some());
}

#[test]
fn a_card_to_read_says_where_the_review_is() {
    let notice = |shown: &Shown| {
        let asks = |d: &&Decision| Some(&d.id) == shown.gate();
        let decision = shown.inbox.iter().find(asks).unwrap().clone();
        both(|| notice(Some(&shown.task), &decision).unwrap_or_default())
    };
    let none = pair(
        "Aucun agent n'a relu ce travail.",
        "No agent reviewed this work.",
    );
    assert_eq!(notice(&Shown::new("agent-review-ask")), none);
    for screen in [
        "agent-review-done",
        "agent-review-nothing",
        "agent-review-failed",
    ] {
        let shown = Shown::new(screen);
        assert_eq!(notice(&shown), shown.says(), "{screen}");
    }
    // Each remark has its answer: nobody says that no agent read the work.
    assert_eq!(notice(&Shown::new("agent-review-handled")), pair("", ""));
}

#[test]
fn a_correction_makes_the_review_old() {
    let mut shown = Shown::new("agent-review-done");
    shown.task.agent_review.as_mut().unwrap().request = Some("req-before".into());
    let [fr, en] = both(|| shown.opinion(None).before.unwrap());
    assert_eq!(fr, "Cette revue date d'avant la dernière correction.");
    assert!(en.contains("before the last correction"), "{en}");
    let button = ask_button(&shown.task, Some(&shown.offer), shown.gate());
    assert_eq!(button.unwrap().again, None);
}

#[test]
fn the_guided_review_says_the_same_opinion() {
    let line = |screen: &str| {
        let shown = Shown::new(screen);
        both(|| in_guided_review(&shown.task, shown.gate()).map(|words| (words.text, words.good)))
    };
    let [fr, en] = line("agent-review-done");
    assert_eq!(
        fr.unwrap(),
        ("Relecteur : 3 remarques, dont 1 grave.".into(), false)
    );
    assert_eq!(en.unwrap().0, "Reviewer: 3 remarks, 1 serious.");
    let [fr, _] = line("agent-review-nothing");
    assert_eq!(fr.unwrap(), ("Relecteur : aucune remarque.".into(), true));
    assert_eq!(line("agent-review-running"), [None, None]);
}

#[test]
fn a_task_without_review_keeps_its_words() {
    let client = MockClient::new();
    let tasks = client.board().unwrap();
    let inbox = client.inbox().unwrap();
    assert!(
        tasks
            .iter()
            .all(|task| standing(task, gate(task, inbox.iter())).is_none())
    );
    assert!(client.roles().unwrap().is_some());
}
