//! What is written in the row of a point: what is wrong with the work, its new text, or why it is
//! dropped. Nothing here starts an agent. A new text is saved as it is written.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Rope};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::field::{self, Field, Hold, Words as Typed};
use super::notice::{Told, tell};
use super::page::{PageIds, Room};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::description::{self, Incoming};
use honeypot_client::board::BoardTask;
use honeypot_core::PrivatePoint;
use honeypot_core::projection::PointView;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, Done, PictureWords, PointGesture, PointKey, RedoIn};

/// The dialog that changes a text.
const WIDTH: f32 = 960.;
/// What this dialog has around the text, with the space above and under it.
const AROUND: f32 = 320.;
const IDS: PageIds = PageIds {
    editor: "point-edit",
    attach: "point-form-picture",
    dictate: "point-form-dictate",
};

/// How long after the last key a new text is saved.
const SAVE_AFTER: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asks {
    /// What is wrong, for "Do again" and "Add to it".
    Redo,
    Edit,
    Drop,
}

/// The words of the three forms.
struct Words {
    title: String,
    text: String,
    placeholder: String,
    /// `None`: a reason has no picture.
    picture: Option<PictureWords>,
    save: String,
    cancel: String,
    foot: String,
}

pub struct Form {
    pub task: TaskId,
    pub key: PointKey,
    asks: Asks,
    field: Field,
    /// The text the service has.
    before: String,
    /// Replaced on the next change, cancelled when the form closes.
    save_timer: Option<Task<()>>,
    saving: bool,
    /// Something was saved since it opened.
    saved: bool,
    /// What happens once everything is saved.
    then: Option<Then>,
}

/// After a new text is saved.
#[derive(Clone)]
enum Then {
    Close,
    Open(TaskId, PointKey, Asks),
}

impl Form {
    pub fn is_editor(&self) -> bool {
        self.asks == Asks::Edit
    }

    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.field.has_keyboard(window, cx)
    }

    /// Words the service does not have. An empty point is never saved.
    fn is_new(&self, cx: &App) -> bool {
        let Typed::Page(page) = &self.field.input else {
            return false;
        };
        has_new_words(page.editor().read(cx).text(), &self.before)
    }
}

fn has_new_words(text: &Rope, before: &str) -> bool {
    let Some((start, _)) = text.char_indices().find(|(_, ch)| !ch.is_whitespace()) else {
        return false;
    };
    let end = text
        .char_indices_at(text.len())
        .reversed()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(start, |(i, ch)| i + ch.len_utf8());
    text.slice(start..end) != before.trim()
}

/// The point the form is about, as it is now.
enum Subject<'a> {
    Shared(&'a BoardTask, &'a PointView),
    Private(&'a PrivatePoint),
}

fn subject<'a>(shell: &'a Shell, task: &'a TaskId, key: &PointKey) -> Option<Subject<'a>> {
    Some(match key {
        PointKey::Shared(id) => {
            let task = shell.store.board_task(task)?;
            let point = task.points.iter().find(|p| p.id == *id)?;
            Subject::Shared(task, point)
        }
        PointKey::Private(id) => {
            Subject::Private(shell.points.visible_private(task).find(|p| &p.id == id)?)
        }
    })
}

fn words(subject: Subject<'_>, asks: Asks) -> Words {
    let edit = |form: model::EditForm| Words {
        title: form.title,
        text: form.text,
        placeholder: form.placeholder,
        picture: Some(form.picture),
        save: form.save,
        cancel: form.cancel,
        foot: form.foot,
    };
    match (subject, asks) {
        (Subject::Private(point), _) => edit(model::edit_private_form(point)),
        (Subject::Shared(_, point), Asks::Edit) => edit(model::edit_form(point)),
        (Subject::Shared(_, point), Asks::Redo) => {
            let form = model::redo_form(point, RedoIn::List);
            Words {
                title: form.title,
                text: form.text,
                placeholder: form.placeholder,
                picture: Some(form.picture),
                save: form.save,
                cancel: form.cancel,
                foot: form.foot,
            }
        }
        (Subject::Shared(task, point), Asks::Drop) => {
            let form = model::drop_form(task, point);
            Words {
                title: form.title,
                text: String::new(),
                placeholder: form.placeholder,
                picture: None,
                save: form.save,
                cancel: form.cancel,
                foot: form.foot,
            }
        }
    }
}

pub fn open(
    shell: &mut Shell,
    task: &TaskId,
    key: PointKey,
    asks: Asks,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if !leave(
        shell,
        Then::Open(task.clone(), key.clone(), asks),
        window,
        cx,
    ) {
        return;
    }
    let Some(subject) = subject(shell, task, &key) else {
        return;
    };
    let words = words(subject, asks);
    let (text, hint) = (&words.text, &words.placeholder);
    let field = if asks == Asks::Edit {
        Field::page(text, hint, save, window, cx)
    } else {
        Field::new(text, hint, (1, 8), save, window, cx)
    };
    field.focus(window, cx);
    if let (Asks::Edit, Typed::Page(page)) = (asks, &field.input) {
        cx.subscribe_in(
            page.editor(),
            window,
            |shell: &mut Shell, input, event: &InputEvent, window, cx| {
                let form = shell.points.form.as_ref();
                let here = form.is_some_and(|form| form.field.id() == input.entity_id());
                if here && matches!(event, InputEvent::Change) {
                    edited(shell, window, cx);
                }
            },
        )
        .detach();
    }
    let before = field.text(cx);
    shell.points.form = Some(Form {
        task: task.clone(),
        key,
        asks,
        field,
        before,
        save_timer: None,
        saving: false,
        saved: false,
        then: None,
    });
    cx.notify();
}

/// The new text of a point is being written here: the row does not show the old one too.
pub fn edits(shell: &Shell, task: &TaskId, key: &PointKey) -> bool {
    let form = shell.points.form.as_ref();
    form.is_some_and(|form| form.asks == Asks::Edit && (&form.task, &form.key) == (task, key))
}

/// Closes what is written in a row. A new text is saved first.
pub fn close(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    if shell.points.busy || shell.points.form.is_none() {
        return false;
    }
    leave(shell, Then::Close, window, cx);
    true
}

/// `false`: a text is on its way, and `then` happens after it.
fn leave(shell: &mut Shell, then: Then, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    let waits = |form: &Form| form.asks == Asks::Edit && (form.saving || form.is_new(cx));
    if shell.points.form.as_ref().is_some_and(waits) {
        if let Some(form) = shell.points.form.as_mut() {
            form.then = Some(then);
        }
        autosave(shell, window, cx);
        // Nothing left to save it on: the task or the point is gone.
        return shell.points.form.is_none();
    }
    shell.points.form = None;
    cx.notify();
    true
}

/// Saves a moment after the last key.
fn edited(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.typed_in_editor();
    let Some(form) = shell.points.form.as_mut() else {
        return;
    };
    form.save_timer = Some(cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SAVE_AFTER).await;
        let _ = this.update_in(cx, autosave);
    }));
}

/// Sends the new text, unless the one before is still on its way: its answer sends the next.
fn autosave(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(form) = shell.points.form.as_ref() else {
        return;
    };
    if form.saving || !form.is_new(cx) {
        return;
    }
    let (task, key) = (form.task.clone(), form.key.clone());
    let project = shell.store.board_task(&task).map(project_of);
    let known = subject(shell, &task, &key).is_some();
    let (Some(project), true, Some(form)) = (project, known, shell.points.form.as_mut()) else {
        shell.points.form = None;
        cx.notify();
        return;
    };
    let (written, input) = (form.field.written(cx), form.field.id());
    let (text, sent) = (written.text.clone(), written.clone());
    form.saving = true;
    form.field.error = None;
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            field::store(client, (&project, &task), written, |text| {
                let text = text.trim();
                match &key {
                    PointKey::Private(id) => {
                        client.edit_private_point(&task, id, text, None).map(drop)?;
                    }
                    PointKey::Shared(id) => {
                        if let Some(edit) = model::edited("", text) {
                            client.edit_point(&task, *id, &edit)?;
                        }
                    }
                }
                Ok(text.to_owned())
            })
        },
        move |shell, result, window, cx| {
            let form = shell.points.form.as_mut();
            let Some(form) = form.filter(|form| form.field.id() == input) else {
                return;
            };
            form.saving = false;
            match result {
                Ok(stored) => {
                    form.field.stored(&stored, &sent, window, cx);
                    // The names of the pictures sent changed, the words did not.
                    form.before = if sent.pictures().is_empty() {
                        text
                    } else {
                        stored
                    };
                    form.saved = true;
                    if form.is_new(cx) {
                        autosave(shell, window, cx);
                    } else {
                        let then = form.then.take();
                        follow(shell, then, window, cx);
                    }
                }
                Err(error) => {
                    // The words stay on screen, with why they are not saved.
                    form.then = None;
                    form.field.error = Some(error);
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

fn follow(shell: &mut Shell, then: Option<Then>, window: &mut Window, cx: &mut Context<Shell>) {
    match then {
        Some(Then::Close) => shell.points.form = None,
        Some(Then::Open(task, key, asks)) => open(shell, &task, key, asks, window, cx),
        None => {}
    }
}

fn receive(shell: &mut Shell, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(form) = shell.points.form.as_mut()
        && form.asks != Asks::Drop
    {
        form.field.receive(files, window, cx);
        let edits = form.asks == Asks::Edit;
        cx.notify();
        if edits {
            edited(shell, window, cx);
        }
    }
}

fn find(shell: &mut Shell) -> Option<&mut Field> {
    shell.points.form.as_mut().map(|form| &mut form.field)
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.points.busy {
        return;
    }
    let Some(form) = &shell.points.form else {
        return;
    };
    let (task, key, asks) = (form.task.clone(), form.key.clone(), form.asks);
    if asks == Asks::Edit {
        close(shell, window, cx);
        return;
    }
    let written = form.field.written(cx);
    let Some(subject) = subject(shell, &task, &key) else {
        shell.points.form = None;
        cx.notify();
        return;
    };
    let Some(project) = shell.store.board_task(&task).map(project_of) else {
        return;
    };
    let before = match subject {
        Subject::Shared(_, point) => Some(point.clone()),
        Subject::Private(_) => None,
    };
    shell.points.busy = true;
    if let Some(form) = shell.points.form.as_mut() {
        form.field.leaves();
    }
    let of = task.clone();
    let completes = before.as_ref().is_some_and(|point| {
        let given = point.opinion();
        given.is_some_and(|opinion| !opinion.good)
    });
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            field::store(client, (&project, &task), written, |text| match &key {
                // Its text only changes, and saves itself.
                PointKey::Private(_) => Ok(()),
                PointKey::Shared(id) => match asks {
                    Asks::Redo => {
                        (client.judge_point(&task, *id, &model::redo(text, None))).map(drop)
                    }
                    Asks::Drop => {
                        let why = model::reason(text);
                        client.drop_point(&task, *id, why.as_deref()).map(drop)
                    }
                    Asks::Edit => Ok(()),
                },
            })
        },
        move |shell, result, window, cx| {
            shell.points.busy = false;
            match result {
                Ok(()) => {
                    shell.points.form = None;
                    tell(
                        shell,
                        Told::new(&of, said(asks, before, completes)),
                        window,
                        cx,
                    );
                }
                Err(error) => {
                    if let Some(form) = shell.points.form.as_mut() {
                        form.field.comes_back(Some(error), window, cx);
                    }
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

fn said(asks: Asks, before: Option<PointView>, completes: bool) -> Done {
    let kind = match asks {
        Asks::Redo if completes => PointGesture::Complete,
        Asks::Redo => PointGesture::Redo,
        Asks::Edit => PointGesture::Edit,
        Asks::Drop => PointGesture::Drop,
    };
    match before {
        Some(point) => model::done(kind, &point),
        None => model::done_private(kind, None),
    }
}

/// What is being done in this row, said at its end in place of its buttons.
pub fn title(shell: &Shell, task: &TaskId, key: &PointKey) -> Option<String> {
    let form = shell.points.form.as_ref()?;
    let here = (&form.task, &form.key) == (task, key);
    here.then(|| subject(shell, task, key))
        .flatten()
        .map(|subject| words(subject, form.asks).title)
}

/// The text of a point, in its own dialog.
pub fn editor(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let form = shell.points.form.as_ref().filter(|form| form.is_editor())?;
    let words = words(subject(shell, &form.task, &form.key)?, form.asks);
    let project = shell.store.board_task(&form.task).map(project_of)?;
    let field = form.field.page_view(
        shell,
        IDS,
        &words.title,
        Some((&project, &form.task)),
        Room::within(window, 16, AROUND),
        Hold { receive, find },
        window,
        cx,
    )?;
    let foot = super::row::meta(words.foot).flex_initial();
    let line = saves_itself(form, cx);
    let body = div().flex().flex_col().gap_2().w_full();
    let body = body.child(field).child(line).child(foot);
    let dismiss = dialog_close("point-edit-close", !shell.points.busy).on_click(cx.listener(
        |shell, _, window, cx| {
            close(shell, window, cx);
        },
    ));
    let panel = modal_panel(WIDTH)
        .max_h(relative(0.92))
        .child(dialog_title(words.title, dismiss))
        .child(
            div()
                .id("point-edit-scroll")
                .min_h_0()
                .overflow_y_scroll()
                .child(body),
        );
    Some(modal("point-edit", panel))
}

/// It saves itself: one button, to leave, and whether it is saved.
fn saves_itself(form: &Form, cx: &mut Context<Shell>) -> Div {
    let done = low(button(
        "point-form-done",
        tr("ui.points.edit.close"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|shell, _, window, cx| {
        close(shell, window, cx);
    }));
    let changed = form.is_new(cx);
    let state = if form.saving || (changed && form.field.error.is_none()) {
        Some("ui.points.saving")
    } else {
        (form.saved && !changed).then_some("ui.points.edit.saved")
    };
    let state = state.map(|key| super::row::meta(tr(key)));
    let line = div().flex().flex_wrap().items_center().gap_2();
    line.child(done).children(state)
}

/// What is wrong, or why it is dropped, in the row of the point.
pub fn render(
    shell: &Shell,
    task: &TaskId,
    key: &PointKey,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let form = shell.points.form.as_ref()?;
    if (&form.task, &form.key) != (task, key) {
        return None;
    }
    let words = words(subject(shell, task, key)?, form.asks);
    let project = shell.store.board_task(task).map(project_of)?;
    let none = PictureWords {
        add: String::new(),
        photo: String::new(),
        remove: String::new(),
    };
    let pictures = words.picture.as_ref().unwrap_or(&none);
    let field = form.field.view(
        shell,
        &words.title,
        Some((&project, task)),
        pictures,
        Hold { receive, find },
        cx,
    );
    let clip = (words.picture.as_ref())
        .map(|words| (form.field).clip("point-form-picture", words, receive, cx));
    let microphone = form.field.microphone("point-form-dictate", cx);
    let foot = div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .min_w_0()
        .child(words.foot);
    let view = div().flex().flex_col().gap_2().w_full().child(field);
    let line = div().flex().flex_wrap().items_center().gap_2();
    let main = low(button("point-form-save", words.save, BtnKind::Primary));
    let main = if shell.points.busy {
        disabled_primary(main)
    } else {
        main.on_click(cx.listener(|shell, _, window, cx| save(shell, window, cx)))
    };
    let cancel = low(button("point-form-cancel", words.cancel, BtnKind::Ghost)).on_click(
        cx.listener(|shell, _, _, cx| {
            shell.points.close_form();
            cx.notify();
        }),
    );
    let line = line.child(main).child(cancel).children(clip);
    Some(view.pt_2().child(line.child(microphone)).child(foot))
}

#[cfg(test)]
mod tests {
    use super::{Rope, has_new_words};

    #[test]
    fn autosave_compares_the_trimmed_words_across_chunks() {
        let before = "déjà écrit 🐝".repeat(900);
        let draft = Rope::from(format!(" \t{before}\u{2003}\n"));
        assert!(!has_new_words(&draft, &before));
        assert!(!has_new_words(&Rope::from(" \t\n"), &before));
        assert!(has_new_words(&draft, &format!("{before}!")));
        assert!(has_new_words(&Rope::from("é"), ""));
    }
}
