//! The private notes of a task, over the window: the passage, the words, and the document they come
//! from. One deleted by mistake comes back.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{PrivateNote, TaskId};
use jiff::Timestamp;

use super::document_answers::{failure, not_sent, text_link};
use super::{document_page, reload};
use crate::app::Shell;
use crate::screens::cut_notice::{named, open_is_quiet, writing, writing_icon};
use crate::screens::description::spawn_on;
use honeypot_client::{Reaction, ReactionKind};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::stamp;

/// The list, while it is open.
#[derive(Default)]
pub struct MyNotes {
    /// `None`: not read yet.
    list: Option<Vec<PrivateNote>>,
    changed: HashMap<String, Fate>,
    scroll: ScrollHandle,
}

/// What the human just did to a note.
enum Fate {
    Working,
    Deleted,
    Failed(String),
}

pub(super) fn open(shell: &mut Shell, cx: &mut Context<Shell>) {
    shell.thread.my_notes = Some(MyNotes::default());
    reload(shell);
    cx.notify();
}

/// Esc; `false`: it was not open.
pub fn close(shell: &mut Shell) -> bool {
    shell.thread.my_notes.take().is_some()
}

/// Through the cache, with what the task page shows. A deleted note keeps its line, to come back.
pub(super) fn read(shell: &mut Shell, task: &TaskId) {
    if shell.thread.my_notes.is_none() {
        return;
    }
    let client = Arc::clone(&shell.store.at(task).client);
    let notes = shell.store.keep(client.private_notes(task));
    let (Some(notes), Some(mine)) = (notes, shell.thread.my_notes.as_mut()) else {
        return;
    };
    let mut list = notes;
    for (at, gone) in mine.list.iter().flatten().enumerate() {
        let deleted = matches!(mine.changed.get(&gone.id), Some(Fate::Deleted));
        if deleted && list.iter().all(|note| note.id != gone.id) {
            list.insert(at.min(list.len()), gone.clone());
        }
    }
    mine.list = Some(list);
}

fn delete(shell: &mut Shell, id: String, window: &mut Window, cx: &mut Context<Shell>) {
    change(shell, id.clone(), window, cx, move |client, task| {
        client
            .delete_private_note(task, &id)
            .map(|()| Fate::Deleted)
            .map(Some)
    });
}

/// Writes the same note again: the service gives it another id.
fn restore(shell: &mut Shell, note: PrivateNote, window: &mut Window, cx: &mut Context<Shell>) {
    let reaction = Reaction {
        kind: ReactionKind::Note,
        version: note.version,
        quote: note.quote,
        text: (!note.text.is_empty()).then_some(note.text),
    };
    change(shell, note.id, window, cx, move |client, task| {
        client.react(task, &note.document, &reaction).map(|_| None)
    });
}

fn change(
    shell: &mut Shell,
    id: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(
        &dyn honeypot_client::ServiceClient,
        &TaskId,
    ) -> honeypot_client::ClientResult<Option<Fate>>
    + Send
    + 'static,
) {
    let (Some(task), Some(mine)) = (shell.thread.task.clone(), shell.thread.my_notes.as_mut())
    else {
        return;
    };
    let was_deleted = matches!(mine.changed.get(&id), Some(Fate::Deleted));
    mine.changed.insert(id.clone(), Fate::Working);
    cx.notify();
    let client = Arc::clone(&shell.store.at(&task).client);
    spawn_on(
        client,
        window,
        cx,
        move |client| job(client, &task),
        move |shell, result, _, cx| {
            let result = result.map_err(|error| not_sent(shell, error));
            let Some(mine) = shell.thread.my_notes.as_mut() else {
                return;
            };
            match result {
                Ok(Some(fate)) => {
                    mine.changed.insert(id, fate);
                }
                // It came back under another id.
                Ok(None) => {
                    mine.changed.remove(&id);
                    mine.list.iter_mut().for_each(|l| l.retain(|n| n.id != id));
                }
                // The line stays gone: "Undo" can be tried again.
                Err(why) if was_deleted => {
                    mine.changed.insert(id, Fate::Deleted);
                    shell.store.error = Some(why.into());
                }
                Err(why) => {
                    mine.changed.insert(id, Fate::Failed(why));
                }
            }
            cx.notify();
        },
    );
}

pub fn dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let mine = shell.thread.my_notes.as_ref()?;
    let shut = dialog_close("my-notes-close", true).on_click(cx.listener(|shell, _, _, cx| {
        close(shell);
        cx.notify();
    }));
    let list = match &mine.list {
        None => div()
            .flex()
            .items_center()
            .gap_2()
            .child(spinner("my-notes-loading"))
            .child(muted(tr("ui.project.loading"))),
        Some(list) if list.is_empty() => muted(tr("ui.document.my_notes.none")),
        Some(list) => {
            let mut rows = div().flex().flex_col();
            for (ix, note) in list.iter().enumerate() {
                let line = row(shell, note, mine.changed.get(&note.id), cx);
                rows = rows.child(if ix > 0 {
                    line.border_t_1().border_color(c(theme::BORDER))
                } else {
                    line
                });
            }
            rows
        }
    };
    let panel = modal_panel(560.)
        .child(dialog_title(tr("ui.document.my_notes"), shut))
        .child(muted(tr("ui.document.my_notes.detail")))
        .child(
            div()
                .id("my-notes-scroll")
                .min_h_0()
                .max_h(px(420.))
                .overflow_y_scroll()
                .track_scroll(&mine.scroll)
                .child(list),
        );
    Some(modal("my-notes", panel))
}

fn row(shell: &Shell, note: &PrivateNote, fate: Option<&Fate>, cx: &mut Context<Shell>) -> Div {
    let cut = open_is_quiet(shell);
    let line = div().flex().items_start().gap_3().py_3();
    if matches!(fate, Some(Fate::Deleted)) {
        let back = note.clone();
        let undo = text_link(format!("note-back-{}", note.id), tr("ui.tree.undo"));
        let undo = writing(undo, cut, cx, move |shell, window, cx| {
            restore(shell, back.clone(), window, cx);
        });
        return line
            .items_center()
            .child(muted(tr("ui.passage.undone.note")))
            .child(undo);
    }
    let mut documents = shell.thread.documents.iter();
    let title = documents
        .find(|d| d.name == note.document)
        .map_or_else(|| note.document.clone(), |d| d.title.clone());
    let from = trf(
        "ui.document.my_notes.from",
        &[
            ("document", title),
            ("version", note.version.to_string()),
            ("when", stamp(note.at, Timestamp::now())),
        ],
    );
    let (name, version) = (note.document.clone(), note.version);
    let from = text_link(format!("note-from-{}", note.id), from)
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .on_click(cx.listener(move |shell, _, _, cx| {
            close(shell);
            document_page::open_at(shell, &name, version, cx);
        }));
    let quote = (!note.quote.is_empty()).then(|| {
        div()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(format!("« {} »", note.quote))
    });
    let failed = match fate {
        Some(Fate::Failed(why)) => Some(failure(why)),
        _ => None,
    };
    let tool = if matches!(fate, Some(Fate::Working)) {
        let id = SharedString::from(format!("note-working-{}", note.id));
        div().p_2().child(spinner(id)).into_any_element()
    } else {
        let id = note.id.clone();
        let button = icon_button_lines(
            SharedString::from(format!("note-delete-{}", note.id)),
            AppIcon::Trash,
            named(tr("ui.document.my_notes.delete"), cut),
            IconBtnKind::Ghost,
        );
        writing_icon(button, cut, cx, move |shell, window, cx| {
            delete(shell, id.clone(), window, cx);
        })
        .into_any_element()
    };
    line.child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .children((!note.text.is_empty()).then(|| div().child(note.text.clone())))
            .children(quote)
            .child(div().flex().child(from))
            .children(failed),
    )
    .child(div().flex_none().child(tool))
}
