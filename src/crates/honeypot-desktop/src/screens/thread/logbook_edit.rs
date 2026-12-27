//! The correction of a card of the logbook, in the place of its text. The questions of the agents
//! show but are not edited. Escape leaves it while nothing is typed.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::batch::BatchId;

use super::home_state::{self, Key};
use super::logbook::{body, labelled};
use super::reload;
use crate::app::{CloseDialog, Shell};
use crate::dictation;
use crate::screens::{cut_notice, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::{BatchCard, NoteDraft, NoteFault, NotePart};

pub(super) struct NoteEdit {
    done: Entity<TextareaState>,
    left: Entity<TextareaState>,
    /// Where the task stands: only the latest batch says it.
    now: Option<Entity<TextareaState>>,
    /// As it was read: the questions, and the words of an older batch.
    before: NoteDraft,
    fault: Option<NoteFault>,
}

impl NoteEdit {
    fn draft(&self, cx: &App) -> NoteDraft {
        let text = |field: &Entity<TextareaState>| field.read(cx).value().to_string();
        NoteDraft {
            done: text(&self.done),
            left: text(&self.left),
            now: self.now.as_ref().map_or(self.before.now.clone(), text),
            decide: self.before.decide.clone(),
        }
    }
}

/// Opens the form with the keyboard in it.
pub(super) fn open(
    shell: &mut Shell,
    batch: &BatchId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let task = shell.thread.task.as_ref();
    let row = task.and_then(|task| task_filter::scene(shell).board(None).find(task).cloned());
    let Some(row) = row else {
        return;
    };
    let entries = &shell.thread.home().book.entries;
    let Some(entry) = entries.iter().find(|entry| entry.batch == *batch) else {
        return;
    };
    let latest = entries.last().is_some_and(|last| last.batch == *batch);
    let before = home_state::with_page(shell, &row, |page| NoteDraft::of(entry, page));
    let mut field = |text: &str, rows: usize| {
        let text = text.to_owned();
        let field = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(rows, 8);
            state.set_value(text, window, cx);
            state
        });
        // What was wrong is corrected by typing.
        let of = batch.clone();
        cx.subscribe(
            &field,
            move |shell: &mut Shell, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change)
                    && let Some(edit) = shell.thread.home_mut().edits.get_mut(&of)
                    && edit.fault.take().is_some()
                {
                    cx.notify();
                }
            },
        )
        .detach();
        field
    };
    let edit = NoteEdit {
        done: field(&before.done, 2),
        left: field(&before.left, 1),
        now: latest.then(|| field(&before.now, 1)),
        before,
        fault: None,
    };
    edit.done.focus_handle(cx).focus(window, cx);
    let home = shell.thread.home_mut();
    home.steps.remove(&Key::Save(batch.clone()));
    home.confirm = None;
    home.edits.insert(batch.clone(), edit);
    cx.notify();
}

fn leave(shell: &mut Shell, batch: &BatchId, window: &mut Window, cx: &mut Context<Shell>) {
    shell.thread.home_mut().edits.remove(batch);
    shell.thread.focus.focus(window, cx);
    cx.notify();
}

fn save(shell: &mut Shell, batch: BatchId, window: &mut Window, cx: &mut Context<Shell>) {
    let home = shell.thread.home_mut();
    let Some(edit) = home.edits.get_mut(&batch) else {
        return;
    };
    let note = match edit.draft(cx).note() {
        Ok(note) => note,
        Err(fault) => {
            edit.fault = Some(fault);
            cx.notify();
            return;
        }
    };
    let key = Key::Save(batch.clone());
    home_state::ask(
        shell,
        key,
        window,
        cx,
        move |client, task| client.write_note(task, &batch, &note),
        |shell, task, entry, _, _| {
            let Some(home) = shell.thread.home_of(task) else {
                return;
            };
            home.edits.remove(&entry.batch);
            if let Some(old) = (home.book.entries.iter_mut()).find(|e| e.batch == entry.batch) {
                *old = entry;
            }
            reload(shell);
        },
    );
}

/// The fields and their buttons.
pub(super) fn form(shell: &mut Shell, card: &BatchCard, cx: &mut Context<Shell>) -> Stateful<Div> {
    let key = Key::Save(card.batch.clone());
    let busy = shell.thread.home().is_busy(&key);
    let cut = cut_notice::open_is_quiet(shell);
    let Some(edit) = shell.thread.home().edits.get(&card.batch) else {
        return div().id("note-edit-none");
    };
    let mut field = |part: NotePart, state: &Entity<TextareaState>| {
        let wrong = edit.fault.filter(|fault| fault.part() == part);
        let input = Textarea::new(state).aria_label(part.label()).disabled(busy);
        let input = dictation::beside(state, input, cx);
        let content = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(input)
            .children(wrong.map(|fault| {
                div()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::DANGER))
                    .child(fault.words())
            }));
        labelled(part.label(), false, content)
    };
    let kept = (!edit.before.decide.is_empty()).then(|| {
        let lines = edit.before.decide.iter().map(|kept| {
            div()
                .flex()
                .flex_col()
                .child(kept.text.clone())
                .child(muted(kept.why.clone()))
        });
        labelled(
            tr("ui.logbook.part.decide"),
            true,
            div().flex().flex_col().gap_1p5().children(lines),
        )
    });
    let fields = [
        Some(field(NotePart::Done, &edit.done)),
        Some(field(NotePart::Left, &edit.left)),
        kept,
        (edit.now.as_ref()).map(|now| field(NotePart::Now, now)),
    ];
    let buttons = if busy {
        home_state::busy_line("note-saving", tr("ui.points.saving"))
    } else {
        let (batch, other) = (card.batch.clone(), card.batch.clone());
        let save = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            save(shell, batch.clone(), window, cx);
        };
        let save_button = low(button("note-save", tr("ui.logbook.save"), BtnKind::Primary));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(cut_notice::writing_main(save_button, cut, cx, save))
            .child(
                low(button(
                    "note-cancel",
                    tr("ui.project.cancel"),
                    BtnKind::Ghost,
                ))
                .on_click(cx.listener(move |this, _, window, cx| leave(this, &other, window, cx))),
            )
    };
    let batch = card.batch.clone();
    body()
        .id(SharedString::from(format!("note-edit-{batch}")))
        .on_action(cx.listener(move |this, _: &CloseDialog, window, cx| {
            let home = this.thread.home();
            let Some(edit) = home.edits.get(&batch) else {
                return;
            };
            let entry = home.book.entries.iter().find(|e| e.batch == batch);
            if entry.is_none_or(|entry| !edit.draft(cx).changed(entry)) {
                leave(this, &batch, window, cx);
            }
        }))
        .children(fields.into_iter().flatten())
        .children(home_state::failed_line(shell, &key).map(|why| labelled("", false, why)))
        .child(labelled("", false, buttons))
}
