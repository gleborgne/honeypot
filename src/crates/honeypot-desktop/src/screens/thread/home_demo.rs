//! `--screen thread-…` (mock): the first page of a task in each of its states.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{logbook, logbook_edit};
use crate::app::Shell;

/// The screens drawn here.
pub(super) const NAMES: [&str; 4] = [
    "thread-logbook",
    "thread-logbook-edit",
    "thread-finished",
    "thread-quiet",
];

pub(super) fn open(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let task = match name {
        "thread-finished" => "t-webhook",
        // The concierge is off: only the words of the agent.
        "thread-quiet" => "t-cache",
        // Three batches, one of them corrected by the human.
        _ => return batches(shell, name == "thread-logbook-edit", window, cx),
    };
    shell.open_task(&TaskId::from(task), window, cx);
}

fn batches(shell: &mut Shell, edit: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let entries = &shell.thread.home().book.entries;
    let Some(batch) = entries.last().map(|entry| entry.batch.clone()) else {
        return;
    };
    if edit {
        logbook_edit::open(shell, &batch, window, cx);
    }
    logbook::reveal(shell, Some(&batch), cx);
}
