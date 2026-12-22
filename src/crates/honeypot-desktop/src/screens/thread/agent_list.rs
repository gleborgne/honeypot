//! The column of the agents of the open task.

use gpui_kit::*;
use jiff::Timestamp;

use super::{Panel, open_panel};
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::mono_label;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::{self as model, AgentGroup, AgentRow, AgentState, Place};

pub(super) fn agents_column(shell: &Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let st = &shell.thread;
    let inbox = prefs::agents_inbox();
    let groups = model::agent_groups(&st.runs, &st.thread, Timestamp::now());
    let view = |id: &'static str, name: AppIcon, label: SharedString, on: bool| {
        let button = square_button(id, name, vec![label], SquareKind::Ghost);
        if on {
            button
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT))
        } else {
            button
        }
    };
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .pl(px(8.))
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.thread.agents.title")),
        )
        .child(
            view(
                "agents-tree",
                AppIcon::ViewTree,
                tr("ui.thread.agents.tree"),
                !inbox,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_agents_inbox(false);
                cx.notify();
            })),
        )
        .child(
            view(
                "agents-inbox",
                AppIcon::Inbox,
                tr("ui.thread.agents.inbox"),
                inbox,
            )
            .on_click(cx.listener(|_, _, _, cx| {
                prefs::set_agents_inbox(true);
                cx.notify();
            })),
        )
        .child(
            view(
                "agents-fold",
                AppIcon::PanelFold,
                tr("ui.thread.agents.fold"),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.agents_shown = Some(false);
                cx.notify();
            })),
        );
    let on_task = !matches!(st.panel, Panel::Agent(_));
    let task = focusable(
        div()
            .id("agents-task")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .px(px(9.))
            .rounded(theme::radius_small())
            .border_1()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.thread.agents.task"))
            .on_click(cx.listener(|this, _, _, cx| open_panel(this, Panel::Talk, cx))),
    )
    .child(icon(AppIcon::NavThread, ICON_SMALL))
    .child(tr("ui.thread.agents.task"));
    let task = if on_task {
        task.bg(c(theme::SURFACE)).border_color(c(theme::TEXT))
    } else {
        task.border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    let mut list = div()
        .id("agents-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_0p5()
        .pb_4()
        .overflow_y_scroll();
    if inbox {
        for row in model::agent_inbox(&groups) {
            list = list.child(agent_item(shell, &row, true, cx));
        }
    } else {
        // Nothing in a worktree: a heading over the only group says nothing.
        let bare = groups.len() == 1 && groups[0].place == Place::Shared;
        for group in &groups {
            let open = bare || group.starts_folded() == st.toggled.contains(&group.place);
            if !bare {
                list = list.child(agent_heading(group, open, cx));
            }
            if open {
                for row in &group.rows {
                    list = list.child(agent_item(shell, row, group.place == Place::Finished, cx));
                }
            }
        }
    }
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .gap_1p5()
        .px(px(10.))
        .pt_4()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(head)
        .child(task)
        .child(list)
}

fn agent_heading(group: &AgentGroup, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let title = group.title();
    let place = group.place.clone();
    let worktree = matches!(place, Place::Worktree(_));
    let label = div().flex_1().min_w_0().truncate().child(title.clone());
    let label = if worktree {
        label
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_META))
    } else {
        label
    };
    focusable(
        div()
            .id(SharedString::from(format!("group-{title}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(36.))
            .px(px(8.))
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let toggled = &mut this.thread.toggled;
                if !toggled.remove(&place) {
                    toggled.insert(place.clone());
                }
                cx.notify();
            })),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .children(
        (worktree || group.place == Place::Finished).then(|| icon(AppIcon::Branch, ICON_SMALL)),
    )
    .child(label)
    .child(
        div()
            .flex_none()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(group.count.to_string()),
    )
}

/// The state of an agent, as a small sign.
fn state_icon(row: &AgentRow) -> AnyElement {
    let sign = |name: AppIcon, color: u32| icon_colored(name, ICON, color).into_any_element();
    match row.state {
        AgentState::Asks => sign(AppIcon::Asking, theme::ACCENT_TEXT_ON_SOFT),
        AgentState::Working | AgentState::Asleep => div()
            .text_color(c(theme::RUNNING))
            .child(spinner(SharedString::from(format!(
                "agent-spin-{}-{}",
                row.agent.execution, row.agent.agent
            ))))
            .into_any_element(),
        AgentState::Queued => sign(AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        AgentState::Done => sign(AppIcon::Check, theme::SUCCESS),
        AgentState::Failed => sign(AppIcon::CircleAlert, theme::DANGER),
    }
}

/// `place`: say in which worktree it works.
fn agent_item(
    shell: &Shell,
    row: &AgentRow,
    place: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let selected = shell.thread.panel == Panel::Agent(row.agent.clone());
    let asks = row.state == AgentState::Asks;
    let agent = row.agent.clone();
    let worktree = row.worktree.clone().filter(|_| place);
    // The mailbox shows the last words of an agent; the tree, what it does.
    let line = match &row.last {
        Some(last) if prefs::agents_inbox() && !asks => last.clone(),
        _ => row.line.clone(),
    };
    let mut item = focusable(
        div()
            .id(SharedString::from(format!(
                "agent-{}-{}",
                agent.execution, agent.agent
            )))
            .flex()
            .flex_none()
            .items_start()
            .gap_2()
            .pl(px(26.))
            .pr(px(8.))
            .py(px(8.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.title.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                open_panel(this, Panel::Agent(agent.clone()), cx);
            })),
    )
    .child(div().flex_none().mt(px(2.)).child(state_icon(row)))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child({
                        let title = div().flex_1().min_w_0().truncate().child(row.title.clone());
                        if row.is_live() {
                            title.font_weight(FontWeight::SEMIBOLD)
                        } else {
                            title
                        }
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(row.age.clone()),
                    ),
            )
            .children((!line.is_empty()).then(|| {
                div()
                    .truncate()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(match row.state {
                        AgentState::Failed => theme::DANGER,
                        _ => theme::TEXT_STRONG_MUTED,
                    }))
                    .child(line)
            }))
            .children(worktree.map(mono_label)),
    );
    if prefs::agents_inbox() {
        item = item.pl(px(8.));
    }
    if asks {
        item = item.bg(c(theme::YOUR_TURN_BG));
    } else if !selected {
        item = item.hover(|s| s.bg(c(theme::SURFACE_MUTED)));
    }
    if selected {
        item = item.border_color(c(theme::TEXT));
        if !asks {
            item = item.bg(c(theme::SURFACE));
        }
    }
    item
}
