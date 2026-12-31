//! The header of the run and the notice of a missing harness.

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::lifecycle::{self};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

pub(super) fn header(
    shell: &Shell,
    card: &TaskCard,
    exec: &ExecutionView,
    compact: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let (bg, fg, dot) = viewmodel::status_colors(exec.status);
    let mode = match exec.mode {
        WorkMode::Worktree => tr("ui.mode.worktree"),
        WorkMode::CurrentBranch => tr("ui.mode.current_branch"),
    };
    let branch = exec.branch.clone().unwrap_or_default();
    // An older execution is only read: the actions apply to the latest one.
    let actions = if shell.cockpit.life.viewing.is_some() {
        div()
    } else {
        lifecycle::action_bar(
            shell,
            card,
            &super::ShownRun::of(exec),
            lifecycle::BarLook::Page,
            cx,
        )
    };
    let meta = viewmodel::join_meta([
        card.project_label(),
        honeypot_view::board::launcher_name(&exec.orchestration).to_owned(),
        mode.to_string(),
        branch,
        lifecycle::header_meta(exec),
    ]);
    let open = shell.cockpit.side_open;
    let toggle = compact.then(|| {
        let label = if open {
            tr("ui.cockpit.details.hide")
        } else {
            tr("ui.cockpit.details.show")
        };
        let button = icon_button("toggle-details", AppIcon::Info, label, IconBtnKind::Ghost);
        let button = if open {
            button.bg(c(theme::SURFACE_MUTED))
        } else {
            button
        };
        button.on_click(cx.listener(|this, _, _, cx| {
            this.cockpit.side_open = !this.cockpit.side_open;
            cx.notify();
        }))
    });
    div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap_3()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(240.))
                .child(
                    div()
                        .font_family(theme::display())
                        .text_size(theme::text_headline())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(card.title.clone()),
                )
                .child(with_tooltip(
                    div()
                        .id("exec-meta")
                        .truncate()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(meta.clone()),
                    meta.into(),
                )),
        )
        .child(chip(
            tr(viewmodel::status_label_key(exec.status)),
            bg,
            fg,
            Some(dot),
        ))
        .child(actions)
        .children(toggle)
        .children(harness_notice(exec).map(|n| div().w_full().child(n)))
}

/// A calm line when a harness the agents of this run use is not installed.
fn harness_notice(exec: &ExecutionView) -> Option<Div> {
    let mut used: Vec<&str> = exec
        .step_agents
        .values()
        .flatten()
        .map(|a| a.harness.as_str())
        .chain(
            exec.lanes
                .iter()
                .map(|l| l.harness.split(" · ").next().unwrap_or(l.harness.as_str())),
        )
        .collect();
    used.sort_unstable();
    used.dedup();
    crate::screens::onboarding::harness_notice(&used)
}
