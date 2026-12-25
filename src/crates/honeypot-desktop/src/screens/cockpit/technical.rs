//! The technical details in short, beside the first page of a task when the window is wide: the
//! steps, the runs, the folders and the checkpoints. The log and the changes stay on their page.

use gpui_kit::*;

use super::side_panel::facts;
use super::steps::step_row;
use crate::app::Shell;
use crate::screens::lifecycle;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

/// `None` until a run is read.
pub fn technical(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let exec = shell.cockpit.exec.as_ref()?;
    let now = jiff::Timestamp::now();
    let steps = (!exec.steps.is_empty()).then(|| {
        let rows = exec.steps.iter().enumerate();
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(div().pb_1().child(section_label(tr("ui.cockpit.steps"))))
            .children(
                rows.map(|(ix, step)| step_row(exec, ix, step, &shell.open_side().accounts, now)),
            )
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .children(steps)
            .child(lifecycle::history_section(shell, &exec.id, cx))
            .child(facts(shell, exec, cx)),
    )
}
