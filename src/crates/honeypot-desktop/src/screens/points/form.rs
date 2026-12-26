//! What is written in the row of a point: what is wrong with the work, its new text, or why it is
//! dropped. Nothing here starts an agent.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::field::{self, Field, Hold};
use super::notice::{Told, tell};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::description::{self, Incoming};
use honeypot_client::board::BoardTask;
use honeypot_core::PrivatePoint;
use honeypot_core::projection::PointView;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, Done, PictureWords, PointGesture, PointKey, RedoIn};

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
    /// The text it opened with.
    before: String,
}

impl Form {
    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.field.input.focus_handle(cx).is_focused(window)
    }
}

/// The point the form is about, as it is now.
enum Subject {
    Shared(Box<(BoardTask, PointView)>),
    Private(PrivatePoint),
}

fn subject(shell: &Shell, task: &TaskId, key: &PointKey) -> Option<Subject> {
    Some(match key {
        PointKey::Shared(id) => {
            let task = shell.store.board_task(task)?;
            let point = task.points.iter().find(|p| p.id == *id)?;
            Subject::Shared(Box::new((task.clone(), point.clone())))
        }
        PointKey::Private(id) => {
            let mine = shell.points.private(task);
            Subject::Private(mine.into_iter().find(|p| &p.id == id)?)
        }
    })
}

fn words(subject: &Subject, asks: Asks) -> Words {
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
        (Subject::Shared(of), Asks::Edit) => edit(model::edit_form(&of.1)),
        (Subject::Shared(of), Asks::Redo) => {
            let form = model::redo_form(&of.1, RedoIn::List);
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
        (Subject::Shared(of), Asks::Drop) => {
            let form = model::drop_form(&of.0, &of.1);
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
    let Some(subject) = subject(shell, task, &key) else {
        return;
    };
    let words = words(&subject, asks);
    let field = Field::new(&words.text, &words.placeholder, (1, 8), save, window, cx);
    field.focus(window, cx);
    let before = field.text(cx);
    shell.points.form = Some(Form {
        task: task.clone(),
        key,
        asks,
        field,
        before,
    });
    cx.notify();
}

fn receive(shell: &mut Shell, files: Vec<Incoming>, _: &mut Window, cx: &mut Context<Shell>) {
    if let Some(form) = shell.points.form.as_mut()
        && form.asks != Asks::Drop
    {
        form.field.receive(files);
        cx.notify();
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
    let written = form.field.written(cx);
    let empty = written.text.trim().is_empty();
    let same = written.text.trim() == form.before.trim();
    let Some(subject) = subject(shell, &task, &key) else {
        shell.points.form = None;
        cx.notify();
        return;
    };
    // Nothing changed, or nothing left to say: the row is as it was.
    if asks == Asks::Edit && (same || empty) {
        if same {
            shell.points.form = None;
        }
        cx.notify();
        return;
    }
    let Some(project) = shell.store.board_task(&task).map(project_of) else {
        return;
    };
    shell.points.busy = true;
    if let Some(form) = shell.points.form.as_mut() {
        form.field.leaves();
    }
    let of = task.clone();
    let before = match &subject {
        Subject::Shared(of) => Some(of.1.clone()),
        Subject::Private(_) => None,
    };
    let completes = before.as_ref().is_some_and(|point| {
        let given = point.opinion();
        given.is_some_and(|opinion| !opinion.good)
    });
    description::spawn_on(
        std::sync::Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            field::store(client, (&project, &task), written, |text| match &key {
                PointKey::Private(id) => client
                    .edit_private_point(&task, id, text.trim(), None)
                    .map(drop),
                PointKey::Shared(id) => match asks {
                    Asks::Redo => {
                        (client.judge_point(&task, *id, &model::redo(text, None))).map(drop)
                    }
                    Asks::Drop => {
                        let why = model::reason(text);
                        client.drop_point(&task, *id, why.as_deref()).map(drop)
                    }
                    Asks::Edit => match model::edited("", text) {
                        Some(edit) => client.edit_point(&task, *id, &edit).map(drop),
                        None => Ok(()),
                    },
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
        .map(|subject| words(&subject, form.asks).title)
}

/// The form of this row, when it is open there.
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
    let words = words(&subject(shell, task, key)?, form.asks);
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
    let empty = form.asks == Asks::Edit && form.field.is_empty(cx);
    let main = low(button("point-form-save", words.save, BtnKind::Primary));
    let main = if shell.points.busy || empty {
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
    let clip = (words.picture.as_ref())
        .map(|words| (form.field).clip("point-form-picture", words, receive, cx));
    let microphone = form.field.microphone("point-form-dictate", cx);
    let foot = div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .min_w_0()
        .child(words.foot);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_2()
            .w_full()
            .child(field)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(main)
                    .child(cancel)
                    .children(clip)
                    .child(microphone),
            )
            .child(foot),
    )
}
