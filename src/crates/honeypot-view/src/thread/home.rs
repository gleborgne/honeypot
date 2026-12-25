//! The first page of a task: how many columns it has, and what is said in short on it.

use honeypot_client::{ChangedFile, Decision, TaskPlace};
use honeypot_core::TaskId;
use honeypot_core::projection::plain;

use super::Block;

/// Under this, everything is in one column.
const TWO_FROM: f32 = 1080.;
/// From here, the request has a column of its own.
const THREE_FROM: f32 = 1700.;
/// From here, the technical details show beside the rest.
const FOUR_FROM: f32 = 1900.;

/// The columns of the page, with the widths of the ones around the conversation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HomeLayout {
    /// The conversation, with the request folded on top of it.
    One,
    /// The conversation, then "where it stands" with the request under it.
    Two { side: f32 },
    /// The request, the conversation, "where it stands".
    Three { request: f32, status: f32 },
    /// The same, then the technical details.
    Four {
        request: f32,
        status: f32,
        details: f32,
    },
}

/// The columns that fit in a page of this width, in logical pixels.
pub fn home_layout(width: f32) -> HomeLayout {
    if width < TWO_FROM {
        HomeLayout::One
    } else if width < THREE_FROM {
        HomeLayout::Two {
            side: (width * 0.34).clamp(360., 520.),
        }
    } else if width < FOUR_FROM {
        HomeLayout::Three {
            request: (width * 0.28).clamp(460., 816.),
            status: (width * 0.22).clamp(370., 600.),
        }
    } else {
        HomeLayout::Four {
            request: (width * 0.23).clamp(460., 816.),
            status: (width * 0.2).clamp(400., 600.),
            details: (width * 0.16).clamp(340., 480.),
        }
    }
}

/// The conversation of a task, with what waits for the human set apart: it never scrolls away
/// with the rest.
#[derive(Debug, Default)]
pub struct HomeTalk {
    /// Asked in the thread, and nobody else looks for the answer.
    pub asks: Vec<Block>,
    /// Waits for the human without a place in the thread: a stuck task.
    pub elsewhere: Vec<Decision>,
    /// Everything else, oldest first.
    pub said: Vec<Block>,
}

pub fn home_talk(blocks: Vec<Block>, inbox: &[Decision], task: &TaskId) -> HomeTalk {
    let elsewhere = inbox
        .iter()
        .filter(|d| d.task == *task)
        .filter(|d| {
            !blocks.iter().any(|b| match b {
                Block::Ask { request, .. } => *request == d.id,
                Block::Proposal { proposal, .. } => *proposal == d.id,
                _ => false,
            })
        })
        .cloned()
        .collect();
    let (asks, said) = blocks
        .into_iter()
        .partition(|b| matches!(b, Block::Ask { held: None, .. }));
    HomeTalk {
        asks,
        elsewhere,
        said,
    }
}

/// The first words of a Markdown text, on one line: no title marks, no bullets, no images, no
/// marks of bold or of code.
pub fn excerpt(text: &str) -> String {
    let line = text
        .lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(['#', '>', '-', '*'])
                .trim_start()
        })
        .filter(|line| !line.is_empty() && !line.starts_with("!["))
        .collect::<Vec<_>>()
        .join(" ");
    plain(&line).chars().take(400).collect()
}

/// The files changed and not committed yet, each with the place it is in.
pub fn changed_files(places: &[TaskPlace]) -> Vec<(&TaskPlace, &ChangedFile)> {
    places
        .iter()
        .filter_map(|place| Some((place, place.git.as_ref()?)))
        .flat_map(|(place, git)| git.files.iter().map(move |file| (place, file)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::mock::board::BIG_TASK;
    use honeypot_client::{PlacesClient, ServiceClient};
    use honeypot_core::RequestId;
    use honeypot_core::event::HumanRequestKind;

    #[test]
    fn the_columns_follow_the_width() {
        assert_eq!(home_layout(620.), HomeLayout::One);
        assert_eq!(home_layout(1079.), HomeLayout::One);
        assert!(matches!(home_layout(1080.), HomeLayout::Two { .. }));
        assert!(matches!(home_layout(1699.), HomeLayout::Two { .. }));
        assert!(matches!(home_layout(1700.), HomeLayout::Three { .. }));
        assert!(matches!(home_layout(1899.), HomeLayout::Three { .. }));
        assert!(matches!(home_layout(1900.), HomeLayout::Four { .. }));
    }

    #[test]
    fn the_conversation_stays_the_widest_column() {
        for width in (1080..5200).step_by(20) {
            let width = width as f32;
            let others = match home_layout(width) {
                HomeLayout::One => unreachable!(),
                HomeLayout::Two { side } => vec![side],
                HomeLayout::Three { request, status } => vec![request, status],
                HomeLayout::Four {
                    request,
                    status,
                    details,
                } => vec![request, status, details],
            };
            let talk = width - others.iter().sum::<f32>();
            let widest = others.into_iter().fold(640., f32::max);
            assert!(talk > widest, "{width}: {talk}");
        }
    }

    fn ask(request: &RequestId, held: Option<&str>) -> Block {
        Block::Ask {
            id: request.to_string(),
            request: request.clone(),
            ask: Some(HumanRequestKind::Review),
            prompt: "Ready?".into(),
            options: Vec::new(),
            from: None,
            held: held.map(str::to_owned),
        }
    }

    #[test]
    fn what_waits_for_the_human_leaves_the_conversation() {
        let inbox = MockClient::new().inbox().unwrap();
        let review = inbox
            .iter()
            .find(|d| d.id.to_string() == "req-diff")
            .unwrap();
        let event = Block::Event {
            id: "e".into(),
            text: "Launched".into(),
            alert: false,
        };
        let asked = ask(&review.id, None);
        let talk = home_talk(vec![event.clone(), asked.clone()], &inbox, &review.task);
        assert_eq!(talk.asks, [asked]);
        assert_eq!(talk.said, [event]);
        // Shown once, and nothing of another task.
        assert!(talk.elsewhere.iter().all(|d| d.id != review.id));
        assert!(talk.elsewhere.iter().all(|d| d.task == review.task));
        // Without a place in the thread, it still shows.
        let talk = home_talk(Vec::new(), &inbox, &review.task);
        assert!(talk.elsewhere.iter().any(|d| d.id == review.id));
    }

    #[test]
    fn what_the_concierge_looks_for_stays_in_the_conversation() {
        let held = ask(&RequestId::from("r"), Some("9:14"));
        let talk = home_talk(vec![held.clone()], &[], &TaskId::from("t"));
        assert!(talk.asks.is_empty());
        assert_eq!(talk.said, [held]);
    }

    #[test]
    fn an_excerpt_keeps_the_words_only() {
        let text = "# Title\n\n![capture 1](attachments/capture-1.png)\n- **one:** `a`\n- two\n";
        assert_eq!(excerpt(text), "Title one: a two");
        assert_eq!(excerpt("  \n"), "");
        // The title of a point is cut: a mark may never be closed.
        let cut = "**trop lourd** : voir [la page](https://a.b/c) *vite* **et l";
        assert_eq!(excerpt(cut), "trop lourd : voir la page vite et l");
    }

    #[test]
    fn the_changed_files_of_every_place_are_listed() {
        let places = MockClient::new().places(&TaskId::from(BIG_TASK)).unwrap();
        let count: usize = places
            .iter()
            .filter_map(|p| p.git.as_ref())
            .map(|git| git.files.len())
            .sum();
        let files = changed_files(&places);
        assert!(count > 0);
        assert_eq!(files.len(), count);
        assert!(
            files
                .iter()
                .all(|(p, f)| p.git.as_ref().unwrap().files.contains(f))
        );
    }
}
