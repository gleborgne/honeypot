//! What the human can do on a whole team, from the head of its task.

use gpui_kit::*;

use super::{Confirm, run, show_error, square};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_core::ExecutionStatus;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

/// Pause, and stop everybody. `None`: this run asks for something else first (it is paused, it
/// was cut), and the usual actions say it.
pub fn team_bar(
    shell: &Shell,
    card: &TaskCard,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let steers = matches!(
        exec.status,
        ExecutionStatus::Running | ExecutionStatus::WaitingAnswer | ExecutionStatus::WaitingReview
    );
    if !steers || shell.store.silent_place(&card.id).is_some() {
        return None;
    }
    let (id, busy) = (exec.id.clone(), shell.cockpit.life.busy.is_some());
    let shape = |button| if busy { disabled(button) } else { button };
    let pause = square(
        "pause",
        AppIcon::Pause,
        tr("ui.calm.steer.pause"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        let id = id.clone();
        let job = move |client: &dyn ServiceClient| client.control(&id, ControlAction::Pause);
        run(this, "pause", window, cx, job, show_error);
    }));
    let stop = square(
        "stop-team",
        AppIcon::Stop,
        tr("ui.team.head.stop"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.cockpit.life.confirm = Some(Confirm::StopTeam);
        cx.notify();
    }));
    let bar = div().flex().items_center().gap_2();
    Some(bar.child(shape(pause)).child(shape(stop)))
}
