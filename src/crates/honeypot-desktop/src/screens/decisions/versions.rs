//! Two versions of a file to choose from, in the queue: the words of the page of the team, and the
//! way to the comparison.

use gpui_kit::*;

use super::choice_row;
use crate::app::Shell;
use crate::screens::thread;
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_view::team::VersionsAsked;

pub(super) fn body(
    shell: &Shell,
    decision: &Decision,
    asked: VersionsAsked,
    alerts: Option<Div>,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
    let id = SharedString::from(format!("versions-compare-{key}"));
    let (task, which, from) = (decision.task.clone(), asked.which, id.clone());
    let compare = button_with_icon(id, AppIcon::Compare, asked.compare, BtnKind::Primary).on_click(
        cx.listener(move |this, _, window, cx| {
            thread::go_compare(this, &task, which.clone(), from.clone(), window, cx);
        }),
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(selectable(format!("versions-{key}"), asked.title).font_weight(FontWeight::MEDIUM))
        .child(muted(asked.kept))
        .child(div().flex().child(compare))
        .children(alerts)
        .child(choice_row(shell, decision, None, cx))
}
