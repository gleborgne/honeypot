//! The conversation with the batches of the logbook between the messages: each card stands where
//! its batch ended.

use std::collections::HashMap;

use jiff::Timestamp;

use super::blocks::Block;
use super::page::Page;

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Block(Block),
    /// The place of its card in [`super::LogbookView::cards`].
    Batch(usize),
}

/// `said`: the blocks of the conversation, oldest first. `only`: the cards alone, for who reads
/// the logbook.
pub fn timeline(page: &Page<'_>, said: Vec<Block>, only: bool) -> Vec<Line> {
    let ended = page.logbook.entries.iter().map(|entry| entry.ended_at);
    let mut batches = ended.enumerate().peekable();
    if only {
        return batches.map(|(at, _)| Line::Batch(at)).collect();
    }
    let entries = page.thread.entries.iter();
    let times: HashMap<&str, Timestamp> = entries.map(|e| (e.id.as_str(), e.ts)).collect();
    let mut lines = Vec::new();
    for block in said {
        if let Some(said_at) = times.get(block.id()) {
            while let Some((at, _)) = batches.next_if(|(_, ended)| ended < said_at) {
                lines.push(Line::Batch(at));
            }
        }
        lines.push(Line::Block(block));
    }
    lines.extend(batches.map(|(at, _)| Line::Batch(at)));
    lines
}
