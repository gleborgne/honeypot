//! What a folder held around a batch. A command does not say which files it writes: what a
//! folder held before and after the batch does.

use std::collections::HashSet;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::Family;
use super::clock::Counted;
use crate::ExecutionEvent;
use crate::projection::Activity;

/// What a folder held at a moment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMark {
    /// It was read between these two moments.
    pub from: Timestamp,
    pub to: Timestamp,
    /// Names the content: a Git tree, or a revision.
    pub tree: String,
}

/// An agent did something that may have changed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    pub at: Timestamp,
    /// It is a command: nothing else says what it wrote.
    pub command: bool,
}

/// The moves of the agents of these runs, by time: both the calls and their results.
pub fn moves(family: &Family) -> Vec<Move> {
    let mut found = Vec::new();
    let counted = Counted::last(family);
    for (run, events) in family.runs {
        // The calls that may write, those that are commands.
        let mut calls: [HashSet<&str>; 2] = Default::default();
        for (at, envelope) in counted.run(run, events) {
            let command = match &envelope.event {
                ExecutionEvent::ToolCall {
                    tool,
                    input,
                    call_id,
                    ..
                } if Activity::may_write(tool) => {
                    let command = Activity::is_command(tool, input);
                    if let Some(id) = call_id {
                        calls[usize::from(command)].insert(id);
                    }
                    command
                }
                ExecutionEvent::ToolResult { call_id, .. } => {
                    let command = calls[1].contains(call_id.as_str());
                    if !command && !calls[0].contains(call_id.as_str()) {
                        continue;
                    }
                    command
                }
                ExecutionEvent::BackgroundCommandChanged(_) => true,
                ExecutionEvent::WorktreeIntegrated { .. } => false,
                _ => continue,
            };
            found.push(Move { at, command });
        }
    }
    found.sort_by_key(|m| m.at);
    found
}

/// The marks whose difference is the work of the batch that lasted from `started` to `ended`,
/// and of no other: the last one before its first move, the first one after its last move, with
/// no move of another batch in between. `None` when one is missing, or when nothing moved.
pub fn around<'a>(
    marks: &'a [FolderMark],
    moves: &[Move],
    started: Timestamp,
    ended: Timestamp,
) -> Option<(&'a FolderMark, &'a FolderMark)> {
    let inside = |m: &&Move| started <= m.at && m.at <= ended;
    let first = moves.iter().find(inside)?.at;
    let last = moves.iter().rev().find(inside)?.at;
    let previous = moves.iter().rev().find(|m| m.at < started);
    let next = moves.iter().find(|m| m.at > ended);
    let before = marks
        .iter()
        .filter(|m| m.to <= first && previous.is_none_or(|p| p.at <= m.from))
        .max_by_key(|m| m.to)?;
    let after = marks
        .iter()
        .filter(|m| last <= m.from && next.is_none_or(|n| m.to <= n.at))
        .min_by_key(|m| m.from)?;
    Some((before, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + second).unwrap()
    }

    fn mark(from: i64, to: i64) -> FolderMark {
        FolderMark {
            from: at(from),
            to: at(to),
            tree: format!("{from}"),
        }
    }

    fn found(marks: &[FolderMark], moves: &[i64], batch: (i64, i64)) -> Option<(String, String)> {
        let moves: Vec<Move> = moves
            .iter()
            .map(|second| Move {
                at: at(*second),
                command: true,
            })
            .collect();
        let pair = around(marks, &moves, at(batch.0), at(batch.1))?;
        Some((pair.0.tree.clone(), pair.1.tree.clone()))
    }

    fn pair(before: &str, after: &str) -> Option<(String, String)> {
        Some((before.to_owned(), after.to_owned()))
    }

    #[test]
    fn a_batch_is_between_the_nearest_marks() {
        // The end of the last batch, the beginning of this one, its end, the next beginning.
        let marks = [mark(10, 11), mark(20, 21), mark(40, 41), mark(50, 51)];
        assert_eq!(found(&marks, &[5, 25, 35], (20, 38)), pair("20", "40"));
        // The mark of the beginning came too late: the end of the last batch.
        assert_eq!(found(&marks, &[5, 20, 35], (20, 38)), pair("10", "40"));
        // One read while the agents wrote says nothing.
        let marks = [mark(10, 11), mark(40, 45), mark(50, 51)];
        assert_eq!(found(&marks, &[5, 42], (39, 43)), pair("10", "50"));
    }

    #[test]
    fn a_batch_never_gets_the_work_of_another() {
        let marks = [mark(10, 11), mark(40, 41)];
        let moves = [15, 30];
        assert_eq!(found(&marks, &moves, (14, 16)), None);
        assert_eq!(found(&marks, &moves, (29, 31)), None);
        // The mark of the beginning of the second one tells them apart.
        let marks = [mark(10, 11), mark(20, 21), mark(40, 41)];
        assert_eq!(found(&marks, &moves, (14, 16)), pair("10", "20"));
        assert_eq!(found(&marks, &moves, (29, 31)), pair("20", "40"));
    }

    #[test]
    fn without_a_move_or_a_mark_nothing_is_said() {
        let marks = [mark(10, 11), mark(40, 41)];
        assert_eq!(found(&marks, &[], (20, 30)), None);
        assert_eq!(found(&marks, &[5], (20, 30)), None);
        assert_eq!(found(&marks[..1], &[25], (20, 30)), None);
        assert_eq!(found(&marks[1..], &[25], (20, 30)), None);
    }
}
