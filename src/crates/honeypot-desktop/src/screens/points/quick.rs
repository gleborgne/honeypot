//! A point noted from anywhere: what the human had selected is already its place. Enter keeps it,
//! no agent starts.

use std::sync::Arc;

use gpui_kit::component::input::InputEvent;
use gpui_kit::*;
use honeypot_client::ClientError;
use honeypot_client::points::PointsRoute;
use honeypot_core::{AgentRef, PointPlace, TaskId};

use super::field::{self, Act, Field, Hold};
use super::notice::{Told, tell};
use super::page::{PageIds, Room};
use super::pick::{self, Pick};
use super::{places, row};
use crate::app::Shell;
use crate::prefs;
use crate::screens::close_task::project_of;
use crate::screens::description::{self, Incoming};
use honeypot_ui::components::*;
use honeypot_ui::layers::{self, Shade};
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch;
use honeypot_view::board::is_over;
use honeypot_view::points::{self as model, For, NoteForm, PointDraft, Undoing};
use honeypot_view::quick_note::offered;

const WIDTH: f32 = 760.;
const LARGE: f32 = 1040.;
/// Rows of text before it grows.
const ROWS: usize = 10;
const LARGE_ROWS: usize = 22;
/// What the card has around the text, with the space above and under it.
const AROUND: f32 = 340.;
const IDS: PageIds = PageIds {
    editor: "point-note-text",
    attach: "point-picture",
    dictate: "point-dictate",
};
/// From the edges of the window.
const MARGIN: f32 = 16.;

/// What became of a point once it is kept.
enum Leaving {
    Stays,
    Sent,
    Refused(ClientError),
}

pub struct Note {
    task: Option<TaskId>,
    place: Option<PointPlace>,
    keep: For,
    /// Who would get it at once. `None`: no agent of the task can, or it is not known yet.
    route: Option<PointsRoute>,
    field: Field,
    /// Where the mouse was: the card opens beside what was selected.
    at: Option<Point<Pixels>>,
    large: bool,
    /// The task is being chosen.
    pub(super) pick: Option<Pick>,
}

#[cfg(test)]
impl super::Points {
    /// The task of the note being written; `None` while it is chosen.
    pub fn noted(&self) -> Option<&TaskId> {
        self.note.as_ref()?.task.as_ref()
    }

    pub fn is_noting(&self) -> bool {
        self.note.is_some()
    }

    pub fn note_text(&self, cx: &App) -> Option<String> {
        self.note.as_ref().map(|note| note.field.text(cx))
    }
}

fn new_field(text: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Shell>) -> Field {
    let save: Act = save;
    let field = Field::page(text, placeholder, save, window, cx);
    if let field::Words::Page(page) = &field.input {
        cx.subscribe(page.editor(), |shell, _, event: &InputEvent, _| {
            if matches!(event, InputEvent::Change) {
                shell.typed_in_editor();
            }
        })
        .detach();
    }
    field
}

/// Opens it with what is selected on the page on screen.
pub fn note_here(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (task, place) = places::here(shell, window, cx);
    // Nobody works any more in a task that is over: it is offered only for what is selected there.
    let goes_on = |id: &TaskId| {
        shell
            .store
            .board_task(id)
            .is_some_and(|task| !is_over(task))
    };
    let task = task.filter(|id| place.is_some() || goes_on(id));
    note_at(shell, task, place, window, cx);
    crate::screens::thread::leave_passage(shell, cx);
}

/// Opens it for this task and this place. The one entry of every "Add a point".
pub fn note_at(
    shell: &mut Shell,
    task: Option<TaskId>,
    place: Option<PointPlace>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if shell.points.busy
        || shell.points.note.is_some()
        || shell.startup.ready
        || shell.new_task.is_open()
    {
        return;
    }
    shell.shortcuts.cancel();
    let task = task.filter(|id| shell.store.board_task(id).is_some());
    // The place is on another task than the one that will be chosen.
    let place = place.filter(|_| task.is_some());
    // On no task: the last one chosen, while work goes on there.
    let task = task.or_else(|| {
        let wanted = [prefs::point_task(), prefs::point_pin()];
        offered(&shell.store.board, wanted).map(|task| task.id.clone())
    });
    let keep = if prefs::note_private() {
        For::Me
    } else {
        For::Task
    };
    let words = model::note_form(&PointDraft::default(), None);
    let field = new_field("", &words.placeholder, window, cx);
    let at = place.as_ref().map(|_| window.mouse_position());
    let pick = task.is_none().then(|| pick::open(window, cx));
    if pick.is_none() {
        field.focus(window, cx);
    }
    let read = task.as_ref().and_then(|id| shell.points.read.get(id));
    let route = read.and_then(|read| read.route.clone());
    shell.points.note = Some(Note {
        task,
        place,
        keep,
        route,
        field,
        at,
        large: false,
        pick,
    });
    ask_route(shell, cx);
    cx.notify();
}

/// Reads who would get a point of the task of the note: the note may open far from its page.
fn ask_route(shell: &Shell, cx: &mut Context<Shell>) {
    let task = shell
        .points
        .note
        .as_ref()
        .and_then(|note| note.task.clone());
    let Some(task) = task else { return };
    let client = Arc::clone(&shell.store.at(&task).client);
    let of = task.clone();
    let asked = (cx.background_executor()).spawn(async move { client.points_route(&of) });
    cx.spawn(async move |this, cx| {
        let Ok(route) = asked.await else { return };
        let _ = this.update(cx, |shell, cx| {
            // Another task may be chosen by now.
            let note = shell.points.note.as_mut();
            if let Some(note) = note.filter(|note| note.task.as_ref() == Some(&task)) {
                note.route = route;
                cx.notify();
            }
        });
    })
    .detach();
}

/// The task was chosen.
pub(super) fn into(shell: &mut Shell, task: TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    prefs::set_point_task(task.as_str());
    if let Some(note) = shell.points.note.as_mut() {
        // What was selected belongs to the page of the first task.
        if note.task.as_ref() != Some(&task) {
            note.place = None;
            note.route = None;
        }
        note.task = Some(task);
        note.pick = None;
        note.field.focus(window, cx);
        ask_route(shell, cx);
        cx.notify();
    }
}

/// Leaves the list of the tasks for the note, when one is already chosen.
pub(super) fn back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    let Some(note) = shell.points.note.as_mut() else {
        return false;
    };
    let back = note.task.is_some() && note.pick.take().is_some();
    if back {
        note.field.focus(window, cx);
        cx.notify();
    }
    back
}

fn receive(shell: &mut Shell, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(note) = shell.points.note.as_mut() {
        note.field.receive(files, window, cx);
        cx.notify();
    }
}

fn find(shell: &mut Shell) -> Option<&mut Field> {
    shell.points.note.as_mut().map(|note| &mut note.field)
}

fn draft(note: &Note, cx: &App) -> PointDraft {
    PointDraft {
        text: note.field.text(cx),
        place: note.place.clone(),
        keep: note.keep,
    }
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    store(shell, None, window, cx);
}

/// `to`: the agent that gets the point as soon as it is kept.
fn store(shell: &mut Shell, to: Option<AgentRef>, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.points.busy {
        return;
    }
    let Some(note) = &shell.points.note else {
        return;
    };
    let card = note.task.as_ref().and_then(|id| shell.store.board_task(id));
    let ready = draft(note, cx).ready(card);
    let written = note.field.written(cx);
    let (noting, card) = match (ready, card) {
        (Ok(noting), Some(card)) => (noting, card),
        (Err(why), _) => {
            if let Some(note) = shell.points.note.as_mut() {
                note.field.error = Some(why.into());
            }
            cx.notify();
            return;
        }
        (Ok(_), None) => return,
    };
    let (task, project) = (card.id.clone(), project_of(card));
    let has_recipient = shell
        .points
        .read
        .get(&task)
        .is_some_and(|read| read.route.is_some());
    let of = task.clone();
    shell.points.busy = true;
    if let Some(note) = shell.points.note.as_mut() {
        note.field.leaves();
    }
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            let done = field::store_note(client, (&project, &of), written, noting)?;
            let (Some(agent), Some(Undoing::Delete(id))) =
                (to, done.undo.as_ref().map(|undo| &undo.call))
            else {
                return Ok((done, Leaving::Stays));
            };
            // The point is kept from here on: a refusal never brings its words back, they would
            // be saved twice.
            let id = [*id];
            Ok(match client.send_points(&of, &id, Some(&agent)) {
                Ok(route) => (model::sent(&id, &route), Leaving::Sent),
                Err(error) => (done, Leaving::Refused(error)),
            })
        },
        move |shell, result, window, cx| {
            shell.points.busy = false;
            match result {
                Ok((done, leaving)) => {
                    shell.points.note = None;
                    prefs::set_point_task(task.as_str());
                    if has_recipient
                        && !matches!(leaving, Leaving::Sent)
                        && let Some(Undoing::Delete(id)) = done.undo.as_ref().map(|one| &one.call)
                    {
                        shell
                            .points
                            .checked
                            .entry(task.clone())
                            .or_default()
                            .insert(*id);
                    }
                    tell(shell, Told::new(&task, done), window, cx);
                    if let Leaving::Refused(error) = leaving {
                        shell.store.error = Some(error.into());
                    }
                }
                Err(error) => {
                    if let Some(note) = shell.points.note.as_mut() {
                        note.field.comes_back(Some(error), window, cx);
                    }
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// The same words in a card of the other size.
fn resize(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(note) = shell.points.note.as_mut() else {
        return;
    };
    note.large = !note.large;
    note.field.focus(window, cx);
    cx.notify();
}

pub fn render(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let note = shell.points.note.as_ref()?;
    let card = note.task.as_ref().and_then(|id| shell.store.board_task(id));
    // The page draws its own pictures. Only saving needs a copy of the text.
    let form = model::note_form(
        &PointDraft {
            place: note.place.clone(),
            keep: note.keep,
            ..PointDraft::default()
        },
        card,
    );
    let wanted = if note.large { LARGE } else { WIDTH };
    let panel = div()
        .id("point-note")
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(wanted.min(viewport_width(window) - 2. * MARGIN)))
        .px_4()
        .py(px(14.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .shadow(theme::shadow_floating())
        .child(head(&form, note, cx));
    let panel = if let Some(pick) = &note.pick {
        panel.child(pick::render(shell, pick, cx))
    } else {
        let label = form.placeholder.clone();
        let place = card.map(|card| (project_of(card), card.id.clone()));
        let place = place.as_ref().map(|(project, task)| (project, task));
        let hold = Hold { receive, find };
        let rows = if note.large { LARGE_ROWS } else { ROWS };
        let room = Room::within(window, rows, AROUND);
        let field = (note.field).page_view(shell, IDS, &label, place, room, hold, window, cx);
        panel
            .children(field)
            .child(tools(&form, cx))
            .child(foot(shell, &form, note, cx))
    };
    let at = note.at;
    Some(layers::over(
        "point-note-layer",
        Shade::None,
        move |layer| {
            let layer = layer.on_click(cx.listener(|shell, _, _, cx| {
                // A click beside does not lose what is written.
                let empty = |note: &Note| note.field.is_empty(cx);
                if shell.points.note.as_ref().is_some_and(empty) {
                    shell.points.close();
                    cx.notify();
                }
            }));
            match at {
                Some(at) => layer.child(
                    anchored()
                        .position(at + point(px(0.), px(14.)))
                        .snap_to_window_with_margin(px(MARGIN))
                        .child(panel),
                ),
                None => layer
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(110.))
                    .child(panel),
            }
        },
    ))
}

fn head(form: &NoteForm, note: &Note, cx: &mut Context<Shell>) -> Div {
    let known = form.task.is_some();
    let title = if known {
        &form.title
    } else {
        &form.quick_title
    };
    let title = div()
        .flex_none()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.clone());
    let task = (form.task.clone()).map(|task| row::meta(task).flex_initial().min_w_0().truncate());
    let change = (known && note.pick.is_none()).then(|| {
        icon_button(
            "point-task",
            AppIcon::UnfoldAll,
            form.change_task.clone(),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            let written = |note: &Note| !note.field.is_sending();
            if shell.points.note.as_ref().is_some_and(written) {
                let pick = pick::open(window, cx);
                if let Some(note) = shell.points.note.as_mut() {
                    note.pick = Some(pick);
                }
            }
            cx.notify();
        }))
    });
    let close = icon_button(
        "point-close",
        AppIcon::Close,
        form.close.clone(),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.points.close();
        cx.notify();
    }));
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(title)
        .children(task)
        .children(change)
        .child(div().flex_1())
        .child(close)
}

/// Its place, then the size of the card.
fn tools(form: &NoteForm, cx: &mut Context<Shell>) -> Div {
    let place = form.place.as_ref().map(|place| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(place.icon, ICON_SMALL))
            .child(div().min_w_0().truncate().child(place.text.clone()))
            .child(
                focusable(
                    div()
                        .id("point-place-remove")
                        .flex_none()
                        .ml_1()
                        .cursor_pointer()
                        .rounded(theme::radius_tiny())
                        .role(Role::Button)
                        .aria_label(form.remove_place.clone())
                        .underline()
                        .hover(|s| s.text_color(c(theme::TEXT))),
                )
                .child(form.remove_place.clone())
                .on_click(cx.listener(|shell, _, window, cx| {
                    let note = shell.points.note.as_mut();
                    if let Some(note) = note.filter(|note| !note.field.is_sending()) {
                        note.place = None;
                        note.field.focus(window, cx);
                    }
                    cx.notify();
                })),
            )
    });
    let larger = icon_button(
        "point-larger",
        AppIcon::Longer,
        form.longer.clone(),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, window, cx| resize(shell, window, cx)));
    div()
        .flex()
        .items_center()
        .gap_1()
        .children(place)
        .child(div().flex_1())
        .child(larger)
}

fn foot(shell: &Shell, form: &NoteForm, note: &Note, cx: &mut Context<Shell>) -> Div {
    let sending = note.field.is_sending();
    let choice = keep_choice(form, sending, cx, |shell: &mut Shell, keep, window, cx| {
        if let Some(note) = shell.points.note.as_mut() {
            note.keep = keep;
            note.field.focus(window, cx);
        }
        cx.notify();
    });
    let save = button("point-save", form.save.clone(), BtnKind::Primary);
    let save = if shell.points.busy || note.field.is_empty(cx) {
        disabled_primary(save)
    } else {
        save.on_click(cx.listener(|shell, _, window, cx| self::save(shell, window, cx)))
    };
    // A point kept for the human goes to nobody.
    let route = note.route.as_ref().filter(|_| note.keep == For::Task);
    let card = note.task.as_ref().and_then(|id| shell.store.board_task(id));
    let send = route.zip(card).map(|(route, card)| {
        let (label, detail) = model::send_note(card, route);
        let send = button_with_icon("point-send", AppIcon::Send, label, BtnKind::Secondary);
        let agent = route.to.agent.clone();
        if shell.points.busy || note.field.is_empty(cx) {
            disabled(send)
        } else {
            with_tooltip(send, detail.into()).on_click(cx.listener(move |shell, _, window, cx| {
                store(shell, Some(agent.clone()), window, cx);
            }))
        }
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(choice)
                .child(div().flex_1())
                .children(send)
                .child(row::meta(form.save_key.clone()))
                .child(save),
        )
        .child(row::meta(form.foot.clone()).flex_initial())
}

/// "Share with the task" or "Keep for myself". The choice is proposed again next time. `sending`:
/// the note left with the choice shown.
pub(super) fn keep_choice<V: 'static>(
    form: &NoteForm,
    sending: bool,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, For, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    let choices: Vec<_> = (form.choices.iter())
        .map(|(keep, label)| {
            let sign = match keep {
                For::Task => AppIcon::Points,
                For::Me => AppIcon::Private,
            };
            (*keep, sign, SharedString::from(label.clone()))
        })
        .collect();
    view_switch::segmented(
        "point-keep",
        form.keep,
        &choices,
        cx,
        move |view, keep, window, cx| {
            if sending {
                return;
            }
            prefs::set_note_private(keep == For::Me);
            on_pick(view, keep, window, cx);
        },
    )
}

/// `--screen points-note`: on a line of code.
pub(super) fn demo(
    shell: &mut Shell,
    task: &TaskId,
    place: PointPlace,
    text: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    note_at(shell, Some(task.clone()), Some(place), window, cx);
    if let Some(note) = shell.points.note.as_mut() {
        note.at = None;
        let text = text.to_owned();
        note.field.put(text, window, cx);
    }
}
