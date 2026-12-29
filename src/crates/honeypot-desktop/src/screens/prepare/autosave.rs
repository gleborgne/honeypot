//! Saving as the human types, and taking what changed elsewhere.

use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;

use super::SAVE_AFTER;
use super::fields::{Fields, is_news};
use crate::app::Shell;
use crate::dictation;
use crate::screens::description::{self};
use honeypot_client::board::BoardTask;
use honeypot_client::*;

/// Saves a moment after the last key.
pub(super) fn edited(
    shell: &mut Shell,
    event: &InputEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if !matches!(event, InputEvent::Change) {
        return;
    }
    shell.typed_in_editor();
    // Read the fields once the user pauses. save() already skips unchanged values.
    shell.prepare.save_timer = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SAVE_AFTER).await;
        let _ = this.update_in(cx, save);
    }));
}

/// Sends what changed since the last save.
fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.prepare;
    let Some(task) = st.task.clone().filter(|_| !st.saving) else {
        return;
    };
    let typed = st.fields(cx);
    let Some(change) = st.saved.change_to(&typed) else {
        return;
    };
    st.saving = true;
    let sent = task.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.change_task(&sent, change),
        move |shell, result, window, cx| {
            let refused = result.err();
            if let Some(error) = &refused {
                shell.store.error = Some(error.clone().into());
            }
            let st = &mut shell.prepare;
            if st.task.as_ref() != Some(&task) {
                return;
            }
            st.saving = false;
            st.failed = refused.is_some();
            if refused.is_none() {
                // An empty name was not sent: the old one stays.
                st.saved = Fields {
                    title: if typed.title.trim().is_empty() {
                        st.saved.title.clone()
                    } else {
                        typed.title.clone()
                    },
                    ..typed
                };
                // Typed while this one was on its way.
                save(shell, window, cx);
            }
        },
    );
    cx.notify();
}

/// Points the inputs at `task`, and follows its changes made elsewhere.
pub(super) fn sync(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Only the page of a task never started shows the text: it says so after this.
    shell.prepare.writing = false;
    let same = shell.prepare.task.as_ref() == Some(&task.id);
    let seen = &shell.prepare.seen;
    if same
        && seen.title == task.title
        && seen.description == task.description
        && seen.criteria == task.success_criteria
    {
        return;
    }
    let board = Fields::of(task);
    if !same {
        // Words said for the previous task do not go in this one.
        for field in [
            shell.prepare.title.clone().into(),
            shell.prepare.text.editor().clone().into(),
            shell.prepare.criteria.clone().into(),
        ] {
            dictation::leave(shell, &field);
        }
        // The last keys of the previous task.
        let st = &mut shell.prepare;
        st.save_timer = None;
        if let Some(previous) = st.task.take()
            && let Some(change) = st.saved.change_to(&st.fields(cx))
        {
            description::spawn_on(
                Arc::clone(&shell.store.at(&previous).client),
                window,
                cx,
                move |client| client.change_task(&previous, change),
                |shell, result, _, _| {
                    if let Err(error) = result {
                        shell.store.error = Some(error.into());
                    }
                },
            );
        }
        let st = &mut shell.prepare;
        st.task = Some(task.id.clone());
        st.saving = false;
        st.failed = false;
        st.starting = false;
        st.naming = false;
        st.listing = false;
        st.launcher = None;
        st.engine = None;
        st.mode = WorkMode::Worktree;
        st.without.clear();
        st.agent_review = None;
        st.options_open = false;
        st.notice = None;
        for input in [&st.when, &st.dep_search] {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }
    let st = &mut shell.prepare;
    if !same || is_news(&board, &st.seen, &st.saved, &st.fields(cx)) {
        st.saved = board.clone();
        st.title
            .update(cx, |i, cx| i.set_value(board.title.clone(), window, cx));
        st.text.set_value(board.description.clone(), window, cx);
        st.criteria.update(cx, |i, cx| {
            i.set_value(board.criteria.join("\n"), window, cx)
        });
    }
    st.seen = board;
}
