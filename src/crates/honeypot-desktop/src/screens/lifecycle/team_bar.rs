//! What the human can do on a whole team, from the head of its task.

use gpui_kit::*;

use super::{Confirm, run, show_error, square};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_core::team_view::TeamView;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::team::{Steer, steer};

/// Pause, and stop everybody. `exec`: the run on screen, which may be an older one. `None`: the
/// run of the team asks for something else first (it is paused, it was cut), and the usual actions
/// say it.
pub fn team_bar(
    shell: &Shell,
    card: &TaskCard,
    team: &TeamView,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let Steer::Team { run: id, can_pause } = steer(team, &exec.id, exec.status) else {
        return None;
    };
    if shell.store.silent_place(&card.id).is_some() {
        return None;
    }
    let busy = shell.cockpit.life.busy.is_some();
    let shape = |button| if busy { disabled(button) } else { button };
    let paused = id.clone();
    let pause = can_pause.then(|| {
        let face = square(
            "pause",
            AppIcon::Pause,
            tr("ui.calm.steer.pause"),
            BtnKind::Secondary,
        );
        shape(face.on_click(cx.listener(move |this, _, window, cx| {
            let id = paused.clone();
            let job = move |client: &dyn ServiceClient| client.control(&id, ControlAction::Pause);
            run(this, "pause", window, cx, job, show_error);
        })))
    });
    let stop = square(
        "stop-team",
        AppIcon::Stop,
        tr("ui.team.head.stop"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        this.cockpit.life.confirm = Some(Confirm::StopTeam { run: id.clone() });
        cx.notify();
    }));
    let bar = div().flex().items_center().gap_2();
    Some(bar.children(pause).child(shape(stop)))
}
