//! A recent conversation is a suffix of the projected transcript. The journal
//! itself is not ordered by delivery, and results can update much older calls.
use honeypot_core::projection::{TranscriptEntry, TranscriptItem};

pub(super) fn start(entries: &[TranscriptEntry], limit: Option<usize>) -> usize {
    let Some(limit) = limit else { return 0 };
    let limit = limit.max(1);
    let at = entries.len().saturating_sub(limit);
    if at == 0 {
        return 0;
    }

    // Keep an ordinary turn intact. A single very long tool loop must not force
    // the whole conversation over the wire on first paint.
    let floor = at.saturating_sub(limit);
    let boundary = entries[floor..=at]
        .iter()
        .rposition(|e| {
            matches!(
                e.item,
                TranscriptItem::HumanMessage {
                    delivered: true,
                    ..
                }
            )
        })
        .map_or(at, |i| floor + i);

    // A held message or outstanding decision must remain accessible even if
    // the agent continued for several pages after the request.
    entries[..boundary]
        .iter()
        .position(|e| {
            matches!(
                e.item,
                TranscriptItem::HumanMessage {
                    delivered: false,
                    ..
                } | TranscriptItem::Permission { decision: None, .. }
                    | TranscriptItem::BackgroundCommand { ended_at: None, .. }
            )
        })
        .unwrap_or(boundary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::{Actor, MessageDelivery};

    fn history() -> Vec<TranscriptEntry> {
        (1..=100)
            .map(|seq| TranscriptEntry {
                seq,
                ts: jiff::Timestamp::UNIX_EPOCH,
                item: TranscriptItem::AgentMessage {
                    text: seq.to_string(),
                },
            })
            .collect()
    }

    fn ask(delivered: bool) -> TranscriptItem {
        TranscriptItem::HumanMessage {
            id: "ask".into(),
            text: "question".into(),
            attachments: vec![],
            delivery: MessageDelivery::NextTurn,
            delivered,
            from: Actor::Human,
        }
    }

    #[test]
    fn bounded_long_turn_and_complete_history() {
        let mut entries = history();
        entries[0].item = ask(true);
        assert_eq!(start(&entries, None), 0);
        assert_eq!(start(&entries, Some(usize::MAX)), 0);
        assert_eq!(start(&entries, Some(30)), 70);
        assert_eq!(start(&entries, Some(0)), 99);
        assert_eq!(start(&[], Some(30)), 0);
    }

    #[test]
    fn expands_to_the_question_and_keeps_waiting_messages() {
        let mut entries = history();
        entries[63].item = ask(true);
        assert_eq!(start(&entries, Some(30)), 63);
        entries[10].item = ask(false);
        assert_eq!(start(&entries, Some(30)), 10);
        entries[10].item = ask(true);
        assert_eq!(start(&entries, Some(30)), 63);
    }
}
