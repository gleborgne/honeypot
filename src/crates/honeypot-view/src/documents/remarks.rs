//! The remarks of the human on a document: where their passages are in the text on screen, where
//! their cards go beside it, and what the bar that sends them says.

use std::ops::Range;

use honeypot_client::board::Author;
use honeypot_client::results::{NewRemark, SendRemarks};
use honeypot_core::remark::{MAX_REMARK_CHARS, MAX_REMARK_QUOTE_CHARS};
use honeypot_core::{Actor, Remark, RemarkPlace};
use honeypot_i18n::{tr, trf, trn};

use super::passage::GestureForm;
use crate::thread::author_name;

/// A part of the text on screen: a block, and bytes of what is read there.
pub type Spot = (usize, Range<usize>);

/// Where the passage of a remark is in these blocks; `None`: this version no longer has it.
///
/// It is where it was, else at the only place that has the same words.
pub fn locate(texts: &[&str], places: &[RemarkPlace]) -> Option<Vec<Spot>> {
    let find = |place: &RemarkPlace| -> Option<Spot> {
        if place.text.trim().is_empty() {
            return None;
        }
        let end = place.start + place.text.len();
        let here = texts
            .get(place.block)
            .and_then(|text| text.get(place.start..end));
        if here == Some(place.text.as_str()) {
            return Some((place.block, place.start..end));
        }
        let mut found = (texts.iter().enumerate()).flat_map(|(block, text)| {
            let all = text.match_indices(place.text.as_str());
            all.map(move |(at, words)| (block, at..at + words.len()))
        });
        let only = found.next()?;
        found.next().is_none().then_some(only)
    };
    let spots: Option<Vec<Spot>> = places.iter().map(find).collect();
    spots.filter(|spots| !spots.is_empty())
}

/// The top of each card: beside its passage, or right under the card before it.
pub fn stack(wanted: &[f32], heights: &[f32], gap: f32) -> Vec<f32> {
    let mut free = 0f32;
    let tops = wanted.iter().zip(heights).map(|(wanted, height)| {
        let top = wanted.max(free);
        free = top + height + gap;
        top
    });
    tops.collect()
}

fn words(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(tr("ui.remarks.fault.empty"));
    }
    match text.chars().count() > MAX_REMARK_CHARS {
        true => Err(trf(
            "ui.passage.fault.too_long",
            &[("max", MAX_REMARK_CHARS.to_string())],
        )),
        false => Ok(text.to_owned()),
    }
}

/// What to keep, or what to correct first, already worded.
pub fn new_remark(
    version: u32,
    quote: &str,
    text: &str,
    places: Vec<RemarkPlace>,
) -> Result<NewRemark, String> {
    let quote = quote.trim();
    if quote.is_empty() {
        return Err(tr("ui.passage.fault.nothing_selected"));
    }
    let placed: usize = places.iter().map(|p| p.text.chars().count()).sum();
    if quote.chars().count().max(placed) > MAX_REMARK_QUOTE_CHARS {
        return Err(tr("ui.remarks.fault.passage"));
    }
    Ok(NewRemark {
        version,
        quote: quote.to_owned(),
        text: words(text)?,
        places,
    })
}

/// The new words of a remark.
pub fn remark_words(text: &str) -> Result<String, String> {
    words(text)
}

/// The same remark, to write it again after "Undo".
pub fn again(remark: &Remark) -> NewRemark {
    NewRemark {
        version: remark.version,
        quote: remark.quote.clone(),
        text: remark.text.clone(),
        places: remark.places.clone(),
    }
}

/// `ids`: the remarks on screen, in the order they are read.
pub fn send_remarks(ids: Vec<String>, message: &str) -> Result<SendRemarks, String> {
    let message = match message.trim().is_empty() {
        true => None,
        false => Some(words(message)?),
    };
    Ok(SendRemarks { ids, message })
}

/// The bar under the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemarksBar {
    /// "3 remarks".
    pub count: String,
    /// "Send to Dev".
    pub send: String,
    /// What the agent does with them.
    pub hint: String,
}

fn agent(author: &Author) -> Option<String> {
    matches!(author.actor, Actor::Agent(_)).then(|| author_name(author))
}

pub fn remarks_count(count: usize) -> String {
    trn("ui.remarks.count", count)
}

pub fn remarks_bar(count: usize, author: &Author) -> RemarksBar {
    let (send, hint) = match agent(author) {
        None => (tr("ui.passage.ask.send_plain"), tr("ui.remarks.hint.plain")),
        Some(who) => {
            let hint = match author.live {
                true => "ui.remarks.hint.live",
                false => "ui.remarks.hint.finished",
            };
            (
                trf("ui.passage.ask.send", &[("who", who.clone())]),
                trf(hint, &[("who", who)]),
            )
        }
    };
    RemarksBar {
        count: remarks_count(count),
        send,
        hint,
    }
}

/// "3 remarks deleted".
pub fn remarks_deleted(count: usize) -> String {
    trn("ui.remarks.deleted", count)
}

/// The form that writes one.
pub fn remark_form() -> GestureForm {
    GestureForm {
        title: tr("ui.remarks.add"),
        placeholder: tr("ui.remarks.placeholder"),
        send: tr("ui.passage.add"),
        change: tr("ui.passage.change"),
    }
}

/// "3 remarks sent to Dev".
pub fn remarks_sent(count: usize, to: &Author) -> String {
    match agent(to) {
        Some(who) => trf("ui.remarks.sent", &[("n", count.to_string()), ("who", who)]),
        None => trn("ui.remarks.sent_plain", count),
    }
}

/// Before the work is approved: what the human wrote and did not send. `None`: nothing.
pub fn remarks_unsent(count: usize) -> Option<String> {
    (count > 0).then(|| trn("ui.remarks.unsent", count))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(block: usize, start: usize, text: &str) -> RemarkPlace {
        RemarkPlace {
            block,
            start,
            text: text.into(),
        }
    }

    #[test]
    fn a_passage_is_where_it_was_or_at_the_only_place_with_its_words() {
        let texts = ["Un titre", "le cache est plein, le cache", "Une image"];
        // The same words are there twice: the place tells which.
        assert_eq!(
            locate(&texts, &[place(1, 20, "le cache")]),
            Some(vec![(1, 20..28)])
        );
        assert_eq!(locate(&texts, &[place(0, 0, "le cache")]), None);
        // It moved to another block.
        assert_eq!(
            locate(&texts, &[place(7, 3, "image")]),
            Some(vec![(2, 4..9)])
        );
        // One part of it is gone: the passage changed.
        let two = [place(0, 0, "Un titre"), place(1, 0, "le disque")];
        assert_eq!(locate(&texts, &two), None);
        assert_eq!(locate(&texts, &[]), None);
        // Bytes that cut a letter are no place.
        assert_eq!(locate(&["é"], &[place(0, 1, "x")]), None);
    }

    #[test]
    fn the_cards_never_cover_each_other() {
        let tops = stack(&[100., 110., 400.], &[50., 60., 20.], 8.);
        assert_eq!(tops, [100., 158., 400.]);
        assert!(stack(&[], &[], 8.).is_empty());
    }

    #[test]
    fn a_remark_needs_a_passage_and_words() {
        assert!(new_remark(1, " ", "Pourquoi ?", Vec::new()).is_err());
        assert!(new_remark(1, "le cache", "  ", Vec::new()).is_err());
        let long = "a".repeat(MAX_REMARK_CHARS + 1);
        assert!(new_remark(1, "le cache", &long, Vec::new()).is_err());
        let kept = new_remark(2, " le cache ", " Pourquoi ? ", Vec::new()).unwrap();
        assert_eq!(
            (kept.quote.as_str(), kept.text.as_str()),
            ("le cache", "Pourquoi ?")
        );
        assert_eq!(send_remarks(Vec::new(), "  ").unwrap().message, None);
        assert!(send_remarks(Vec::new(), &long).is_err());
    }

    #[test]
    fn the_bar_says_who_gets_them_and_when() {
        let mut author = Author {
            actor: Actor::Agent(honeypot_core::AgentRef {
                execution: "r1".into(),
                agent: "dev-1".into(),
            }),
            name: Some("Dev".into()),
            label: None,
            live: false,
        };
        let finished = remarks_bar(3, &author);
        author.live = true;
        let live = remarks_bar(3, &author);
        assert_ne!(finished.hint, live.hint);
        for words in [&finished.send, &finished.hint, &live.hint] {
            assert!(words.contains("Dev"), "{words}");
        }
        assert!(finished.count.contains('3'));
        assert!(remarks_sent(3, &author).contains("Dev"));
        author.actor = Actor::Human;
        assert!(!remarks_bar(1, &author).send.contains("Dev"));
        assert_eq!(remarks_unsent(0), None);
        assert!(remarks_unsent(2).unwrap().contains('2'));
    }
}
