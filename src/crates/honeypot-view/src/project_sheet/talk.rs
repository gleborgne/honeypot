//! The conversation of the project, from top to bottom: what was said, the cards the agent
//! proposed and the news of the tasks, each at its place.

use honeypot_client::{TranscriptEntry, TranscriptItem};
use honeypot_core::KanbanColumn;
use honeypot_core::project_conversation::{Card, CardAction, ConversationView, TaskNews};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;

use crate::viewmodel::{ChatMessage, chat_messages};

#[derive(Debug, Clone, PartialEq)]
pub enum Piece {
    Said(Vec<ChatMessage>),
    Card(Card),
    News(TaskNews),
}

/// Where something of `at` goes among the entries: after the turn it belongs to, never in the
/// middle of the words of the agent.
fn place(entries: &[TranscriptEntry], at: Timestamp) -> usize {
    for (n, entry) in entries.iter().enumerate() {
        if entry.ts < at {
            continue;
        }
        match entry.item {
            TranscriptItem::TurnCompleted => return n + 1,
            TranscriptItem::HumanMessage { .. } => return n,
            _ => {}
        }
    }
    entries.len()
}

pub fn pieces(entries: &[TranscriptEntry], view: &ConversationView) -> Vec<Piece> {
    let cards = view.conversation.cards.iter();
    let cards = cards.map(|card| (card.at, Piece::Card(card.clone())));
    let news = view.news.iter();
    let news = news.map(|news| (news.at, Piece::News(news.clone())));
    let mut between: Vec<(usize, Timestamp, Piece)> = cards
        .chain(news)
        .map(|(at, piece)| (place(entries, at), at, piece))
        .collect();
    between.sort_by_key(|(place, at, _)| (*place, *at));
    let mut out = Vec::new();
    let mut from = 0;
    let say = |out: &mut Vec<Piece>, part: &[TranscriptEntry]| {
        let messages = chat_messages(part);
        if !messages.is_empty() {
            out.push(Piece::Said(messages));
        }
    };
    for (place, _, piece) in between {
        if place > from {
            say(&mut out, &entries[from..place]);
            from = place;
        }
        out.push(piece);
    }
    say(&mut out, &entries[from..]);
    out
}

/// What a card is about: its title, then what it would do.
pub fn card_words(card: &Card, launcher: Option<&str>) -> (String, String) {
    match &card.action {
        CardAction::NewTask {
            title, description, ..
        } => {
            let new = match launcher {
                Some(name) => trf("ui.sheet.card.new_with", &[("name", name.to_owned())]),
                None => tr("ui.sheet.card.new"),
            };
            let what = description.trim();
            let text = if what.is_empty() {
                new
            } else {
                format!("{new}. {what}")
            };
            (title.clone(), text)
        }
        CardAction::Message {
            task_title, text, ..
        } => (
            trf("ui.sheet.card.add_to", &[("task", task_title.clone())]),
            trf("ui.sheet.card.quoted", &[("text", text.clone())]),
        ),
    }
}

/// "« Export the journal » is ready to read again."
pub fn news_words(news: &TaskNews) -> String {
    let key = match news.column {
        KanbanColumn::ToReview => "ui.sheet.news.review",
        KanbanColumn::WaitingAnswer => "ui.sheet.news.answer",
        KanbanColumn::Done => "ui.sheet.news.done",
        KanbanColumn::Failed => "ui.sheet.news.failed",
        KanbanColumn::Cancelled => "ui.sheet.news.cancelled",
        KanbanColumn::PausedQuota => "ui.sheet.news.quota",
        KanbanColumn::Interrupted => "ui.sheet.news.stopped",
        KanbanColumn::Todo | KanbanColumn::InProgress => "ui.sheet.news.going",
    };
    trf(key, &[("task", news.title.clone())])
}
