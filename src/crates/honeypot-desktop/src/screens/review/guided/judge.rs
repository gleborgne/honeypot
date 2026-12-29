//! What the human says of a request: "It is good", "Do again" with a note, "Look again". The
//! screen shows it at once, and takes it back when the service refuses.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::super::ReviewState;
use super::{Guided, change, decide, reads, select};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::description::Incoming;
use crate::screens::points::{self, field};
use crate::store::Problem;
use field::{Field, Hold};
use honeypot_client::ServiceClient;
use honeypot_view::points::{PointGesture, PointKey};
use honeypot_view::review::{Selected, after_good, beside, open_request};

actions!(review_guide, [NextLine, PreviousLine, ItIsGood, DoAgain]);

/// The keys, as their tooltips say them.
pub(super) const GOOD_KEY: &str = "V";
pub(super) const REDO_KEY: &str = "X";

/// The arrows change the request, V says it is good, X writes what is wrong. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("Review && !Input");
    vec![
        KeyBinding::new("down", NextLine, ctx),
        KeyBinding::new("up", PreviousLine, ctx),
        KeyBinding::new("v", ItIsGood, ctx),
        KeyBinding::new("x", DoAgain, ctx),
    ]
}

pub(in crate::screens::review) fn on_keys(
    root: Stateful<Div>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    root.on_action(cx.listener(|this, _: &NextLine, _, cx| step(this, true, cx)))
        .on_action(cx.listener(|this, _: &PreviousLine, _, cx| step(this, false, cx)))
        .on_action(cx.listener(|this, _: &ItIsGood, window, cx| {
            on_key(this, &[PointGesture::Good], window, cx)
        }))
        .on_action(cx.listener(|this, _: &DoAgain, window, cx| {
            let kinds = [PointGesture::Redo, PointGesture::Complete];
            on_key(this, &kinds, window, cx)
        }))
}

fn step(shell: &mut Shell, down: bool, cx: &mut Context<Shell>) {
    let open = shell.review.guided.open.as_ref();
    let next = open.and_then(|open| beside(&open.review(shell, false)?, down));
    if let Some(next) = next {
        select(shell, next, cx);
    }
}

/// Presses a button of the open request, when it has it.
fn on_key(shell: &mut Shell, kinds: &[PointGesture], window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return;
    };
    let shown = (open.review(shell, false)).and_then(|review| open_request(&review));
    let cut = shell.store.cut_for(&open.task).is_some();
    let Some(shown) = shown.filter(|_| !cut) else {
        return;
    };
    let mut buttons = shown.main.iter().map(|gesture| gesture.kind);
    let kind = buttons.find(|kind| kinds.contains(kind));
    if let Some(kind) = kind.filter(|kind| shown.offers(*kind)) {
        act(shell, shown.point, kind, window, cx);
    }
}

/// What a button of the request does.
pub(super) fn act(
    shell: &mut Shell,
    point: u64,
    kind: PointGesture,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_menu = None;
    cx.notify();
    let Some(open) = shell.review.guided.open.as_ref() else {
        return;
    };
    let writes = matches!(
        kind,
        PointGesture::Good | PointGesture::Redo | PointGesture::Complete | PointGesture::Recheck
    );
    if open.over || open.sending || (writes && open.writing.is_sending(point)) {
        return;
    }
    match kind {
        PointGesture::Good => good(shell, point, window, cx),
        PointGesture::Redo | PointGesture::Complete => start_note(shell, point, window, cx),
        PointGesture::Recheck => look_again(shell, point, window, cx),
        _ => {
            let task = open.task.clone();
            points::show(shell, &task, Some(PointKey::Shared(point)), window, cx);
        }
    }
}

fn good(shell: &mut Shell, point: u64, window: &mut Window, cx: &mut Context<Shell>) {
    let open = shell.review.guided.open.as_ref();
    let next = open.and_then(|open| after_good(&open.review(shell, false)?, point));
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    let (task, seen) = (open.task.clone(), open.seen());
    let says = open.writing.good(point, seen);
    open.notes.remove(&point);
    if let Some(next) = next {
        select(shell, next, cx);
    }
    // The button that had the keyboard is gone: the keys stay those of the review.
    shell.review.focus.focus(window, cx);
    let of = task.clone();
    let job = move |client: &dyn ServiceClient| {
        client.judge_point(&of, point, &says).map_err(Problem::from)
    };
    let done = move |shell: &mut Shell, result, w: &mut Window, cx: &mut Context<Shell>| {
        judged(shell, &task, point, result, w, cx);
    };
    reads::run(shell, &of_task(shell), window, cx, job, done);
}

fn of_task(shell: &Shell) -> TaskId {
    let open = shell.review.guided.open.as_ref();
    open.map_or_else(|| TaskId::from(""), |open| open.task.clone())
}

/// The service answered: what was shown at once stays, or goes back to what it was.
fn judged<T>(
    shell: &mut Shell,
    task: &TaskId,
    point: u64,
    result: Result<T, Problem>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(guided) = shell.review.guided.of(task) else {
        return;
    };
    match result {
        Ok(_) => {
            guided.writing.judgement_in(point);
            if guided.writing.note(point).is_none() {
                guided.notes.remove(&point);
            }
        }
        Err(problem) => {
            guided.writing.judgement_refused(point);
            // Nothing is sent on an opinion the service does not have.
            guided.held = None;
            shell.store.error = Some(problem);
        }
    }
    if of_task(shell) == *task {
        shell.review.guided.stale = true;
        reads::follow(shell, window, cx);
        decide::resume(shell, window, cx);
    }
}

fn look_again(shell: &mut Shell, point: u64, window: &mut Window, cx: &mut Context<Shell>) {
    let task = of_task(shell);
    change(shell, cx, |open| {
        open.writing.look_again(point);
        open.notes.remove(&point);
    });
    shell.review.focus.focus(window, cx);
    let of = task.clone();
    reads::run(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| client.restore_point(&of, point).map_err(Problem::from),
        move |shell, result, window, cx| judged(shell, &task, point, result, window, cx),
    );
}

/// Opens the form of "do again", with the note it already has.
fn start_note(shell: &mut Shell, point: u64, window: &mut Window, cx: &mut Context<Shell>) {
    let task = of_task(shell);
    let known = shell.store.board_task(&task);
    let Some(known) = known.and_then(|t| t.points.iter().find(|p| p.is(point)).cloned()) else {
        return;
    };
    select(shell, Selected::Request(point), cx);
    change(shell, cx, |open| open.writing.start_note(&known));
    let open = shell.review.guided.open.as_ref();
    let shown = open.and_then(|open| open_request(&open.review(shell, false)?));
    let Some(form) = shown.and_then(|shown| shown.form) else {
        return;
    };
    let field = note_field(&form.text, &form.placeholder, window, cx);
    field.focus(window, cx);
    change(shell, cx, |open| {
        open.notes.insert(point, field);
    });
}

pub(super) fn note_field(
    text: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Field {
    Field::new(text, placeholder, (1, 8), save_note, window, cx)
}

/// "Note": the request is to do again, for this reason.
pub(super) fn save_note(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.pull(cx);
    let task = of_task(shell);
    let Some(project) = shell.store.board_task(&task).map(project_of) else {
        return;
    };
    if shell.store.cut_for(&task).is_some() {
        return;
    }
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    let Some(Selected::Request(point)) = open.writing.selected else {
        return;
    };
    if open.over || open.sending || open.writing.is_sending(point) {
        return;
    }
    let Some(written) = open.note().map(|field| {
        field.error = None;
        field.written(cx)
    }) else {
        return;
    };
    let seen = open.seen();
    open.writing.redo(point, seen.clone());
    shell.review.focus.focus(window, cx);
    cx.notify();
    let of = task.clone();
    reads::run(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| {
            field::store(client, (&project, &of), written, |text| {
                let says = honeypot_view::points::redo(text, seen);
                client.judge_point(&of, point, &says)
            })
        },
        move |shell, result, window, cx| {
            // Refused, the form comes back with its words, and says why.
            let result = result.map_err(|why| {
                if let Some(field) =
                    (shell.review.guided.of(&task)).and_then(|guided| guided.notes.get_mut(&point))
                {
                    field.error = Some(why.clone());
                }
                Problem::from(why.to_string())
            });
            judged(shell, &task, point, result, window, cx);
        },
    );
}

pub(super) fn cancel_note(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    change(shell, cx, |open| {
        if let Some(Selected::Request(point)) = open.writing.selected {
            open.writing.close_note(point);
            open.notes.remove(&point);
        }
    });
    shell.review.focus.focus(window, cx);
}

fn receive(shell: &mut Shell, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(field) = find(shell) {
        field.receive(files, window, cx);
        cx.notify();
    }
}

fn find(shell: &mut Shell) -> Option<&mut Field> {
    shell.review.guided.open.as_mut().and_then(Guided::note)
}

/// How the note on screen is reached again by its pictures.
pub(super) const HOLD: Hold = Hold { receive, find };

impl ReviewState {
    /// The note of the open request.
    pub(super) fn note_field(&self) -> Option<&Field> {
        let open = self.guided.open.as_ref()?;
        let Some(Selected::Request(point)) = open.writing.selected else {
            return None;
        };
        open.writing.note(point)?;
        open.notes.get(&point)
    }
}
