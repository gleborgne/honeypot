//! What a click on a gesture does. The same for the tab and for the Board.

use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::projection::PointView;

use super::band;
use super::form::{self, Asks};
use super::notice::{Told, tell};
use crate::app::Shell;
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_view::points::{self as model, PointGesture, PointKey};

pub fn act(
    shell: &mut Shell,
    task: &TaskId,
    key: &PointKey,
    kind: PointGesture,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_menu = None;
    cx.notify();
    if shell.points.busy {
        return;
    }
    match key {
        PointKey::Shared(id) => shared(shell, task, *id, kind, window, cx),
        PointKey::Private(id) => private(shell, task, id, kind, window, cx),
    }
}

fn shared(
    shell: &mut Shell,
    task: &TaskId,
    id: u64,
    kind: PointGesture,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    use PointGesture as G;
    let Some(card) = shell.store.board_task(task) else {
        return;
    };
    let Some(before) = card.points.iter().find(|p| p.id == id).cloned() else {
        return;
    };
    let order = |up: bool| model::moved(card, id, up);
    let order = match kind {
        G::Up => order(true),
        G::Down => order(false),
        _ => None,
    };
    let of = task.clone();
    let key = PointKey::Shared(id);
    match kind {
        G::Redo | G::Complete => form::open(shell, task, key, Asks::Redo, window, cx),
        G::Edit => form::open(shell, task, key, Asks::Edit, window, cx),
        G::Drop => form::open(shell, task, key, Asks::Drop, window, cx),
        G::Share => {}
        G::Send => band::send_one(shell, task, id, window, cx),
        G::Up | G::Down => {
            let Some(order) = order else { return };
            run(shell, task, before, kind, window, cx, move |client| {
                client.order_points(&of, &order).map(drop)
            });
        }
        G::Good => run(shell, task, before, kind, window, cx, move |client| {
            client.judge_point(&of, id, &model::good(None)).map(drop)
        }),
        G::TakeBack => run(shell, task, before, kind, window, cx, move |client| {
            client.take_back_point(&of, id).map(drop)
        }),
        G::CancelPromise => run(shell, task, before, kind, window, cx, move |client| {
            client.promise_points(&of, &[id], None).map(drop)
        }),
        G::Restore | G::Recheck => run(shell, task, before, kind, window, cx, move |client| {
            client.restore_point(&of, id).map(drop)
        }),
        G::Delete => run(shell, task, before, kind, window, cx, move |client| {
            client.delete_point(&of, id).map(drop)
        }),
    }
}

fn run(
    shell: &mut Shell,
    task: &TaskId,
    before: PointView,
    kind: PointGesture,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<()> + Send + 'static,
) {
    let of = task.clone();
    shell.call_to(
        shell.machine_of(task),
        window,
        cx,
        job,
        move |shell, (), window, cx| {
            // Answered: it is no longer what the human reads.
            let ends = matches!(kind, PointGesture::Good | PointGesture::Delete);
            if ends && shell.points.is_open(&of, &PointKey::Shared(before.id)) {
                shell.points.open.remove(&of);
            }
            tell(
                shell,
                Told::new(&of, model::done(kind, &before)),
                window,
                cx,
            );
        },
    );
}

fn private(
    shell: &mut Shell,
    task: &TaskId,
    id: &str,
    kind: PointGesture,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let of = task.clone();
    match kind {
        PointGesture::Edit => {
            let key = PointKey::Private(id.to_owned());
            form::open(shell, task, key, Asks::Edit, window, cx);
        }
        PointGesture::Share => {
            let id = id.to_owned();
            let review = shell.store.board_task(task).is_some_and(model::review);
            shell.call_to(
                shell.machine_of(task),
                window,
                cx,
                {
                    let of = of.clone();
                    move |client| client.share_private_point(&of, &id, review)
                },
                move |shell, point, window, cx| {
                    let done = model::done_private(kind, Some(&point));
                    tell(shell, Told::new(&of, done), window, cx);
                },
            );
        }
        // Held here while it can be undone: no other machine has it.
        PointGesture::Delete => {
            shell.points.leaving.insert((of.clone(), id.to_owned()));
            let done = model::done_private(kind, None);
            tell(shell, Told::new(&of, done).held(id), window, cx);
        }
        _ => {}
    }
}
