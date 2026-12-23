//! The draft of a description: following the task, writing, discarding, saving.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Draft, Mode};
use crate::app::Shell;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::i18n::tr;

pub(super) fn is_closed(shell: &Shell, task: &TaskId) -> bool {
    shell.description.closed.contains(task)
        || shell
            .store
            .client
            .closed_tasks()
            .is_ok_and(|closed| closed.iter().any(|t| &t.id == task))
}

/// The saved description of the selected task; `None` while it loads.
pub(super) fn saved_text(shell: &Shell, task: &TaskId) -> Option<String> {
    let info = shell
        .cockpit
        .life
        .info
        .as_ref()
        .filter(|_| shell.cockpit.selected.as_ref() == Some(task));
    if let Some((saved_task, text)) = &shell.description.just_saved
        && saved_task == task
        && info.is_none_or(|i| i.description != *text)
    {
        return Some(text.clone());
    }
    info.map(|i| i.description.clone())
}

/// Points the panel at `task`: the draft of the previous task is kept if it has changes, the
/// draft of `task` comes back if it had one.
pub(super) fn sync(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.description;
    if st.task.as_ref() == Some(task) {
        return;
    }
    if let Some(previous) = st.task.take()
        && st.editing
    {
        let text = st.editor.read(cx).value().to_string();
        if model::is_dirty(&st.base, &text) {
            st.drafts.insert(
                previous,
                Draft {
                    base: std::mem::take(&mut st.base),
                    text,
                    mode: st.mode,
                },
            );
        }
    }
    st.task = Some(task.clone());
    st.confirm_delete = None;
    match st.drafts.remove(task) {
        Some(draft) => {
            st.editing = true;
            st.mode = draft.mode;
            st.base = draft.base;
            st.editor
                .update(cx, |e, cx| e.set_value(draft.text, window, cx));
        }
        None => {
            st.editing = false;
            st.mode = Mode::Preview;
            st.base.clear();
        }
    }
}

/// Opens the editor on the saved text (or keeps the draft already open).
pub(super) fn start_writing(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if !shell.description.editing {
        let saved = saved_text(shell, task).unwrap_or_default();
        let st = &mut shell.description;
        st.editing = true;
        st.base = saved.clone();
        st.editor.update(cx, |e, cx| e.set_value(saved, window, cx));
    }
    shell.description.mode = Mode::Write;
    let editor = shell.description.editor.clone();
    editor.update(cx, |e, cx| e.focus(window, cx));
    cx.notify();
}

/// Drops the draft and shows the saved text.
pub(super) fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.description;
    st.editing = false;
    st.mode = Mode::Preview;
    let base = std::mem::take(&mut st.base);
    st.editor.update(cx, |e, cx| e.set_value(base, window, cx));
    cx.notify();
}

/// Runs `job` off the UI thread, then `done` on it with the result (errors included).
pub(crate) fn spawn<T: Send + 'static>(
    shell: &Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = shell.store.client.clone();
    let running = cx
        .background_executor()
        .spawn(async move { job(client.as_ref()) });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            done(shell, result, window, cx);
            shell.reload_live(window, cx);
        });
    })
    .detach();
}

/// Saves the draft of the selected task (Ctrl+S or the save button).
pub(super) fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.description;
    let Some(task) = st.task.clone() else {
        return;
    };
    if !st.editing || st.saving {
        return;
    }
    let Some(project) = shell.store.task(&task).map(|t| t.project.clone()) else {
        return;
    };
    let text = st.editor.read(cx).value().to_string();
    shell.description.saving = true;
    cx.notify();
    let sent = text.clone();
    spawn(
        shell,
        window,
        cx,
        move |client| client.set_task_description(&project, &task, &sent),
        move |shell, result, _, cx| {
            let st = &mut shell.description;
            st.saving = false;
            match result {
                Ok(()) => {
                    if st
                        .task
                        .as_ref()
                        .is_some_and(|t| shell.cockpit.selected.as_ref() == Some(t))
                    {
                        let current = st.editor.read(cx).value().to_string();
                        // Typed while saving: the draft stays open on the newer text.
                        if current == text {
                            st.editing = false;
                            st.mode = Mode::Preview;
                        }
                        st.base = text.clone();
                    }
                    st.just_saved = st.task.clone().map(|t| (t, text));
                }
                Err(ClientError::Api { code, .. }) if code == "task_closed" => {
                    if let Some(task) = st.task.clone() {
                        st.closed.insert(task);
                    }
                    shell.store.error = Some(tr("ui.description.read_only").to_string().into());
                }
                Err(error) => shell.store.error = Some(error.into()),
            }
            cx.notify();
        },
    );
}
