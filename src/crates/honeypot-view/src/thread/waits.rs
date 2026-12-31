//! What waits for the human at the top of a task, one card each, the most pressing first.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_i18n::trn;

use honeypot_core::event::HumanRequestKind;
use honeypot_core::{RequestId, asks_question};

use super::page::Page;
use super::{Block, HomeLayout, HomeTalk, home_layout};
use crate::board::{Mood, at_work, holds, is_circles};
use crate::decision_queue::told_elsewhere;
use crate::documents::{QuestionCard, question_card, standing_answer};
use crate::team::versions_path;
use crate::viewmodel::decisions_by_card;

#[derive(Debug, Clone, PartialEq)]
pub enum WaitingCard {
    /// Asked in the conversation. `held`: nothing goes on without the answer.
    Ask { block: Block, held: bool },
    /// Asked elsewhere.
    Request { decision: Decision, held: bool },
    /// An agent works and gets nowhere: its tries.
    Circles(Decision),
    /// The other alerts of the task, in one card.
    Alerts(Vec<Decision>),
}

impl WaitingCard {
    /// Only a decision that can wait may leave the task page without an answer.
    pub fn dismissible(&self) -> Option<&RequestId> {
        match self {
            Self::Ask {
                block: Block::Ask { request, .. },
                held: false,
            } => Some(request),
            Self::Request {
                decision,
                held: false,
            } => Some(&decision.id),
            _ => None,
        }
    }

    /// What holds the work, then what goes wrong, then what can wait.
    fn rank(&self) -> u8 {
        match self {
            Self::Ask { held: true, .. } | Self::Request { held: true, .. } => 0,
            Self::Circles(_) => 1,
            Self::Alerts(_) => 2,
            Self::Ask { .. } | Self::Request { .. } => 3,
        }
    }
}

/// `asks` and `elsewhere` are those of [`super::HomeTalk`].
pub fn waiting_cards(
    task: &BoardTask,
    asks: Vec<Block>,
    elsewhere: Vec<Decision>,
    inbox: &[Decision],
) -> Vec<WaitingCard> {
    let (circles, others): (Vec<_>, Vec<_>) = elsewhere.into_iter().partition(is_circles);
    let mut cards: Vec<WaitingCard> = asks
        .into_iter()
        .map(|block| {
            let held = match &block {
                Block::Ask { request, .. } => holds_ask(task, request, inbox),
                _ => false,
            };
            WaitingCard::Ask { block, held }
        })
        .collect();
    cards.extend(circles.into_iter().map(WaitingCard::Circles));
    for mut card in decisions_by_card(&others) {
        let alerts = matches!(card[0].body, DecisionBody::StuckAlert { .. });
        cards.push(if alerts {
            WaitingCard::Alerts(card)
        } else {
            let decision = card.remove(0);
            let held = holds(task, &decision);
            WaitingCard::Request { decision, held }
        });
    }
    cards.sort_by_key(WaitingCard::rank);
    cards
}

/// Nothing goes on in the task without the answer to this question of its conversation.
pub fn holds_ask(task: &BoardTask, request: &RequestId, inbox: &[Decision]) -> bool {
    let known = inbox.iter().find(|decision| decision.id == *request);
    // Not in the inbox yet: nobody at work is then what tells.
    known.map_or(at_work(task) == 0, |decision| holds(task, decision))
}

/// The first line of what an agent asks is the question, the rest explains it.
pub fn question_parts(prompt: &str) -> (String, String) {
    let prompt = prompt.trim();
    let (question, rest) = prompt.split_once('\n').unwrap_or((prompt, ""));
    (question.trim().to_owned(), rest.trim().to_owned())
}

/// What is asked in the conversation is this question of a document ([`asks_question`]). Never the
/// two versions of a file: a team asks them itself, and any words given to them choose one.
pub fn asks_the_same(ask: Option<HumanRequestKind>, prompt: &str, question: &str) -> bool {
    ask.is_some_and(|ask| asks_question(ask, prompt, question)) && versions_path(prompt).is_none()
}

/// The narrowest page where a question and its answers share a line, in logical pixels.
const ONE_LINE_PAGE: f32 = 760.;

/// Whether the questions have the whole width of a page wide enough for one line each.
pub fn has_room_for_lines(width: f32) -> bool {
    width >= ONE_LINE_PAGE && home_layout(width) == HomeLayout::One
}

/// A question short enough to stand on one line with its answers, and its explanation on a small
/// one under it. One without answers to pick needs its own words, and a long explanation must be
/// read whole.
pub fn fits_one_line(question: &str, rest: &str, options: &[String]) -> bool {
    let answers: usize = options.iter().map(|option| option.chars().count()).sum();
    question.chars().count() <= 140
        && !rest.contains('\n')
        && rest.chars().count() <= 120
        && (1..=60).contains(&answers)
}

/// Everything that waits for the human in a task, or was just answered: one list, one form.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Waits {
    /// "3 to decide"; `None` when nothing is asked.
    pub title: Option<String>,
    /// "none of them holds the work".
    pub note: Option<String>,
    /// What holds the work, the alerts, what can wait, then what was answered and can change.
    pub list: Vec<Wait>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Wait {
    /// Asked in the conversation, or known from the inbox.
    Card(WaitingCard),
    /// Asked by a document, and perhaps in the conversation too.
    Question(QuestionCard),
}

impl Wait {
    fn rank(&self) -> u8 {
        match self {
            Self::Card(card) => card.rank(),
            Self::Question(card) if !card.is_open() => 4,
            Self::Question(card) if card.head.mood == Mood::Yours => 0,
            Self::Question(_) => 3,
        }
    }

    pub(super) fn asks(&self) -> bool {
        match self {
            Self::Card(card) => {
                matches!(card, WaitingCard::Ask { .. } | WaitingCard::Request { .. })
            }
            Self::Question(card) => card.is_open(),
        }
    }
}

/// `talk`: what [`super::home_talk`] set apart. An answer stays in the list while it can change;
/// after that it is in the document and in the logbook.
pub fn waits(page: &Page<'_>, talk: &HomeTalk) -> Waits {
    let task = &page.row.task;
    let inbox = page.scene.inbox;
    let told = told_elsewhere(inbox.iter().filter(|d| d.task == task.id));
    let mut asks = talk.asks.clone();
    asks.retain(|block| !matches!(block, Block::Ask { request, .. } if told.contains(request)));
    let mut elsewhere = talk.elsewhere.clone();
    elsewhere.retain(|decision| !told.contains(&decision.id));
    let mut list = Vec::new();
    for question in page.questions {
        let asked = &question.asked;
        let answer = standing_answer(asked);
        let talked = answer.is_none() && asked.talk.is_some();
        if talked || answer.is_some_and(|answer| !answer.can_change) {
            continue;
        }
        // The concierge looks for the answer: the conversation says until when.
        let looked_for = talk.said.iter().any(|block| match block {
            Block::Ask {
                ask,
                prompt,
                held: Some(_),
                ..
            } => asks_the_same(*ask, prompt, &asked.question.text),
            _ => false,
        });
        if looked_for && answer.is_none() {
            continue;
        }
        let place = (question.document.as_str(), question.title.as_str());
        let by = page.author(&question.document);
        let mut card = question_card(place, asked, by, page.cut.is_some(), page.now());
        let twin = asks.iter().position(|block| match block {
            Block::Ask { ask, prompt, .. } => asks_the_same(*ask, prompt, &asked.question.text),
            _ => false,
        });
        if let Some(at) = twin {
            if answer.is_some() {
                // Answered in the document only: the conversation still waits, its card says it.
                continue;
            }
            if let Block::Ask { request, .. } = asks.remove(at) {
                let held = holds_ask(task, &request, inbox);
                card = card.also_asked(request, held);
            }
        }
        list.push(Wait::Question(card));
    }
    let cards = waiting_cards(task, asks, elsewhere, inbox);
    list.extend(cards.into_iter().map(Wait::Card));
    list.sort_by_key(Wait::rank);
    Waits::of(list)
}

/// What one document asks, in one line of the first page of the task. Its questions are answered in
/// the document, where the text that explains them is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentAsks {
    pub document: String,
    /// "3 decisions on Menu plan".
    pub text: String,
    /// The work waits for one of them.
    pub held: bool,
}

impl Waits {
    /// Apart from the rest, one line for each document that still asks something, the ones that
    /// hold the work first. An answer given is in its document, where it can change.
    pub fn take_documents(&mut self) -> Vec<DocumentAsks> {
        let mut found: Vec<(QuestionCard, usize)> = Vec::new();
        for wait in std::mem::take(&mut self.list) {
            let Wait::Question(card) = wait else {
                self.list.push(wait);
                continue;
            };
            if !card.is_open() {
                continue;
            }
            // The list is sorted: the first question of a document is its most pressing one.
            match found.iter_mut().find(|(c, _)| c.document == card.document) {
                Some((_, count)) => *count += 1,
                None => found.push((card, 1)),
            }
        }
        let line = |(card, count): (QuestionCard, usize)| DocumentAsks {
            text: trn("ui.waits.on_document", count).replace("%{title}", card.title.trim()),
            held: card.head.mood == Mood::Yours,
            document: card.document,
        };
        found.into_iter().map(line).collect()
    }

    /// After document questions and any review shown elsewhere have been taken out,
    /// attach the task's alerts once, to its first request in priority order.
    /// Proposals and agents going in circles have their own specialised cards.
    pub fn take_cards(&mut self) -> Vec<(WaitingCard, Vec<Decision>)> {
        let mut cards: Vec<_> = std::mem::take(&mut self.list)
            .into_iter()
            .filter_map(|wait| match wait {
                Wait::Card(card) => Some((card, Vec::new())),
                Wait::Question(_) => None,
            })
            .collect();
        let request = cards.iter().position(|(card, _)| match card {
            WaitingCard::Ask { .. } => true,
            WaitingCard::Request { decision, .. } => {
                !matches!(decision.body, DecisionBody::TaskProposal { .. })
            }
            _ => false,
        });
        let alerts = cards
            .iter()
            .position(|(card, _)| matches!(card, WaitingCard::Alerts(_)));
        if let (Some(to), Some(from)) = (request, alerts) {
            if let WaitingCard::Alerts(alerts) = &mut cards[from].0 {
                let alerts = std::mem::take(alerts);
                cards[to].1 = alerts;
            }
            cards.remove(from);
        }
        cards
    }

    fn of(list: Vec<Wait>) -> Self {
        let count = list.iter().filter(|wait| wait.asks()).count();
        let held = list.iter().any(|wait| wait.rank() == 0);
        Self {
            title: (count > 0).then(|| trn("ui.glance.to_decide", count)),
            note: (count > 0 && !held).then(|| trn("ui.waits.holds_nothing", count)),
            list,
        }
    }

    pub fn without_hidden(mut self, hidden: &std::collections::BTreeSet<RequestId>) -> Self {
        self.list.retain(|wait| match wait {
            Wait::Card(card) => card.dismissible().is_none_or(|id| !hidden.contains(id)),
            Wait::Question(_) => true,
        });
        Self::of(self.list)
    }

    /// Keep a final acknowledgement available, after the document questions.
    pub fn after_reading(&mut self, request: &RequestId) -> Option<Decision> {
        if self.list.iter().any(|wait| match wait {
            Wait::Question(_) => false,
            Wait::Card(WaitingCard::Request { decision, .. }) => decision.id != *request,
            _ => true,
        }) {
            return None;
        }
        let index = self
            .list
            .iter()
            .position(|wait| matches!(wait, Wait::Card(_)))?;
        let Wait::Card(WaitingCard::Request { decision, .. }) = self.list.remove(index) else {
            return None;
        };
        *self = Self::of(std::mem::take(&mut self.list));
        Some(decision)
    }

    /// Without the work to review: the page already shows it, beside what the reviewer says.
    pub fn beside_the_review(self, inbox: &[Decision]) -> Self {
        let review = |decision: &Decision| matches!(decision.body, DecisionBody::DiffReview { .. });
        let work = |wait: &Wait| match wait {
            Wait::Card(WaitingCard::Request { decision, .. }) => review(decision),
            // Asked in the conversation too.
            Wait::Card(WaitingCard::Ask {
                block: Block::Ask { request, .. },
                ..
            }) => inbox.iter().any(|d| d.id == *request && review(d)),
            _ => false,
        };
        Self::of(self.list.into_iter().filter(|wait| !work(wait)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::{ServiceClient, StallRule};

    fn ask(decision: &Decision) -> Block {
        Block::Ask {
            id: decision.id.to_string(),
            request: decision.id.clone(),
            ask: Some(HumanRequestKind::AskHuman),
            prompt: "Ready?".into(),
            options: Vec::new(),
            from: None,
            held: None,
        }
    }

    /// A task of the demo, its question, and its alerts.
    fn circling() -> (BoardTask, Decision, Vec<Decision>) {
        let mock = MockClient::new();
        let task = mock.board().unwrap();
        let task = task.into_iter().find(|t| t.id.as_str() == "t-azure");
        let inbox = mock.inbox().unwrap();
        let of_task = |d: &&Decision| d.task.as_str() == "t-azure";
        let alerts = inbox.iter().filter(of_task).cloned().collect();
        let mut question = inbox
            .iter()
            .find(|d| matches!(d.body, DecisionBody::Question { .. }))
            .cloned()
            .unwrap();
        question.id = RequestId::from("asked");
        question.task = "t-azure".into();
        (task.unwrap(), question, alerts)
    }

    #[test]
    fn hiding_one_decision_keeps_the_others_and_never_hides_a_blocker() {
        let (_, decision, _) = circling();
        let hidden = std::collections::BTreeSet::from([decision.id.clone()]);
        let mut other = decision.clone();
        other.id = "different".into();
        let waiting = Wait::Card(WaitingCard::Request {
            decision: other,
            held: false,
        });
        let question = |held| {
            Wait::Card(WaitingCard::Ask {
                block: ask(&decision),
                held,
            })
        };
        let visible = Waits::of(vec![question(false), waiting.clone()]).without_hidden(&hidden);
        assert_eq!(visible, Waits::of(vec![waiting]));
        let held = Waits::of(vec![question(true)]);
        assert_eq!(held.clone().without_hidden(&hidden), held);
    }

    fn names(cards: &[WaitingCard]) -> Vec<&'static str> {
        cards
            .iter()
            .map(|card| match card {
                WaitingCard::Ask { held: true, .. } => "held",
                WaitingCard::Ask { .. } => "neutral",
                WaitingCard::Request { .. } => "request",
                WaitingCard::Circles(_) => "circles",
                WaitingCard::Alerts(_) => "alerts",
            })
            .collect()
    }

    #[test]
    fn alerts_share_one_request_and_remain_visible_without_it() {
        let (_, question, alerts) = circling();
        let alerts = alerts
            .into_iter()
            .filter(|d| !is_circles(d))
            .collect::<Vec<_>>();
        assert!(alerts.len() > 1);
        let stalled = Wait::Card(WaitingCard::Alerts(alerts.clone()));
        let asked = Wait::Card(WaitingCard::Ask {
            block: ask(&question),
            held: false,
        });
        let request = Wait::Card(WaitingCard::Request {
            decision: question,
            held: true,
        });
        let cards = Waits::of(vec![request, stalled.clone(), asked.clone()]).take_cards();
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].1, alerts);
        assert!(cards[1].1.is_empty());
        let cards = Waits::of(vec![stalled.clone(), asked]).take_cards();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].1, alerts);
        let cards = Waits::of(vec![stalled]).take_cards();
        assert_eq!(cards, vec![(WaitingCard::Alerts(alerts), vec![])]);
    }

    #[test]
    fn what_can_wait_comes_after_what_goes_wrong() {
        let (task, question, alerts) = circling();
        let asks = vec![ask(&question)];
        let inbox = [question];
        let cards = waiting_cards(&task, asks, alerts, &inbox);
        assert_eq!(names(&cards), ["circles", "alerts", "neutral"]);
        // Its tries have a card of their own, and are not told twice.
        let WaitingCard::Alerts(others) = &cards[1] else {
            panic!("the other alerts");
        };
        assert!(others.iter().all(|d| !matches!(
            d.body,
            DecisionBody::StuckAlert {
                rule: StallRule::GoesInCircles,
                ..
            }
        )));
    }

    #[test]
    fn the_work_to_review_leaves_the_list_when_the_page_shows_it() {
        let (_, question, _) = circling();
        let inbox = MockClient::new().inbox().unwrap();
        let work = |d: &&Decision| matches!(d.body, DecisionBody::DiffReview { .. });
        let card = |decision: Decision| {
            let held = true;
            Wait::Card(WaitingCard::Request { decision, held })
        };
        let work = inbox.iter().find(work).cloned().unwrap();
        let mut alone = Waits::of(vec![card(work.clone())]);
        assert_eq!(alone.after_reading(&work.id), Some(work.clone()));
        assert!(alone.title.is_none());
        let mut blocked = Waits::of(vec![card(work.clone()), card(question.clone())]);
        assert_eq!(blocked.after_reading(&work.id), None);
        assert_eq!(blocked.list.len(), 2);
        let said = Wait::Card(WaitingCard::Ask {
            block: ask(&work),
            held: true,
        });
        let all = Waits::of(vec![card(work), said, card(question)]);
        let left = all.beside_the_review(&inbox);
        assert_eq!(left.list.len(), 1);
        assert_eq!(left.title, Some(trn("ui.glance.to_decide", 1)));
    }

    #[test]
    fn a_long_question_is_not_put_on_one_line() {
        let answers = ["Keep it".to_owned(), "Remove it".to_owned()];
        assert!(fits_one_line("Keep the old shortcut?", "", &answers));
        let explained = |why: &str| fits_one_line("Keep the old shortcut?", why, &answers);
        assert!(explained("It is in the menu."));
        assert!(!explained("It is in the menu.\nNobody uses it."));
        assert!(!explained(&"It is in the menu. ".repeat(8)));
        assert!(!fits_one_line("Which one?", "", &[]));
        assert!(!fits_one_line("Which one?", "", &["word ".repeat(20)]));
        let (question, rest) = question_parts(" Keep it?\nIt is in the menu. ");
        assert_eq!(
            (question.as_str(), rest.as_str()),
            ("Keep it?", "It is in the menu.")
        );
    }

    #[test]
    fn a_question_takes_one_line_only_in_a_page_with_the_room() {
        assert!(has_room_for_lines(1070.) && has_room_for_lines(800.));
        // Narrow, or in the column beside the conversation.
        assert!(!has_room_for_lines(700.) && !has_room_for_lines(1500.));
    }

    #[test]
    fn what_holds_the_work_comes_first() {
        let (mut task, question, alerts) = circling();
        for agent in &mut task.glance.agents {
            agent.wait = Some(honeypot_core::projection::WaitReason::Human);
        }
        let asks = vec![ask(&question)];
        let cards = waiting_cards(&task, asks, alerts, &[question]);
        assert_eq!(names(&cards), ["held", "circles", "alerts"]);
    }
}
