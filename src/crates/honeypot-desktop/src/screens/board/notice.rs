//! What was just done on the Board, said at its bottom for a few seconds with "Undo".

use std::time::Instant;

use gpui_kit::*;
use honeypot_core::{MachineId, RequestId};
use jiff::Timestamp;

use crate::app::Shell;
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::motion::{MENU_UP, appear};
use honeypot_view::board::{Filter, is_circles};

pub(super) enum Taken {
    /// Everything was marked as seen: the mark there was before on each machine.
    Seen {
        marks: Vec<(Option<MachineId>, Timestamp)>,
        /// The names of the machines that did not take it.
        missed: Vec<String>,
    },
    /// Alerts hidden here. The service is told once it can no longer be undone.
    Alert(Hidden),
    /// The last point was checked: nothing to undo.
    AllChecked,
}

pub(super) struct Hidden {
    alerts: Vec<RequestId>,
    machine: Option<MachineId>,
    /// It said "goes in circles": only that one comes back after new failures.
    circles: bool,
}

/// Says it. What was still to undo before is settled.
pub(super) fn tell(shell: &mut Shell, taken: Taken, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(before) = shell.board.notice.start(taken, Instant::now()) {
        settle(shell, before, window, cx);
    }
    cx.notify();
}

/// Too late to undo.
pub(super) fn settle(
    shell: &mut Shell,
    taken: Taken,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Taken::Alert(hidden) = taken else {
        return;
    };
    let Hidden {
        alerts, machine, ..
    } = hidden;
    // Nothing waits to be sent to a service that does not answer: the alert comes back.
    if machine.is_none() && shell.store.last_known().is_some() {
        shell.store.leaving.clear();
        shell.reload_live(window, cx);
        return;
    }
    let hidden = alerts.clone();
    shell.call_to(
        machine,
        window,
        cx,
        move |client| Ok(hidden.iter().try_for_each(|id| client.dismiss_alert(id))),
        move |this, result, _, _| {
            this.store.leaving.retain(|id| !alerts.contains(id));
            this.store.acted(result);
        },
    );
}

/// "Mark everything as seen". What still asks for something stays in the band.
pub(super) fn all_seen(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if !shell.board.list && shell.board.filter.is_some_and(is_news) {
        shell.board.set_filter(None);
    }
    let machines = shell.store.answering();
    let names: Vec<_> = (shell.store.away.iter())
        .map(|away| (away.id().clone(), away.name().to_owned()))
        .collect();
    shell.call(
        window,
        cx,
        // What is new on a machine that did not take it stays in the band.
        move |_| {
            let mut marks = Vec::new();
            let mut missed = Vec::new();
            let mut refused = None;
            for (machine, client) in machines {
                match client.seen() {
                    Ok(mark) => marks.extend(mark.map(|mark| (machine, mark))),
                    Err(error) => {
                        let name = names.iter().find(|(id, _)| Some(id) == machine.as_ref());
                        let here = || tr("ui.since.this_computer").to_string();
                        missed.push(name.map_or_else(here, |(_, name)| name.clone()));
                        refused = refused.or(Some(error));
                    }
                }
            }
            match refused {
                Some(error) if marks.is_empty() => Err(error),
                _ => Ok((marks, missed)),
            }
        },
        |this, (marks, missed), window, cx| {
            if !marks.is_empty() {
                tell(this, Taken::Seen { marks, missed }, window, cx);
            }
        },
    );
}

fn is_news(filter: Filter) -> bool {
    matches!(
        filter,
        Filter::Decisions | Filter::Finished | Filter::Documents
    )
}

/// The alert leaves its card at once.
pub(super) fn hide_alert(
    shell: &mut Shell,
    alert: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Alone: another alert of the same agent tells another trouble, and nobody read it.
    let alerts = vec![alert.id.clone()];
    let taken = Taken::Alert(Hidden {
        alerts: alerts.clone(),
        machine: shell.machine_asking(&alert.id),
        circles: is_circles(alert),
    });
    tell(shell, taken, window, cx);
    shell.store.leaving.extend(alerts);
    shell.reload_live(window, cx);
}

fn undo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match shell.board.notice.undo() {
        Some(Taken::Seen { marks, .. }) => {
            for (machine, mark) in marks {
                shell.call_to(
                    machine,
                    window,
                    cx,
                    move |client| client.put_visit(mark),
                    |_, (), _, _| {},
                );
            }
        }
        Some(Taken::Alert(_)) => {
            shell.store.leaving.clear();
            shell.reload_live(window, cx);
        }
        Some(Taken::AllChecked) | None => {}
    }
    cx.notify();
}

/// Over the preview of a card, which must not cover "Undo".
pub(super) fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<impl IntoElement + use<>> {
    let (text, can_undo) = match shell.board.notice.current()? {
        Taken::Seen { missed, .. } if missed.is_empty() => (tr("ui.since.all_seen"), true),
        Taken::Seen { missed, .. } => {
            let names = missed.join(", ");
            (trf("ui.since.seen_except", &[("names", names)]), true)
        }
        Taken::Alert(hidden) if !hidden.circles => (tr("ui.board.alert.hidden"), true),
        Taken::Alert(_) => (
            format!(
                "{}. {}",
                tr("ui.board.alert.hidden"),
                tr("ui.board.alert.hidden_help")
            )
            .into(),
            true,
        ),
        Taken::AllChecked => (tr("ui.since.all_checked"), false),
    };
    let label = tr("ui.tree.undo");
    let actions = can_undo.then(|| {
        said_action("board-undo", label.clone())
            .child(label)
            .on_click(cx.listener(|this, _, window, cx| undo(this, window, cx)))
    });
    let card = said_card("board-said", text, actions);
    let place = div().absolute().left_0().right_0().bottom(px(64.));
    let place = place.flex().justify_center();
    Some(place.child(deferred(appear("said", MENU_UP, card)).with_priority(1)))
}
