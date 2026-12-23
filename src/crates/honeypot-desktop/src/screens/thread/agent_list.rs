//! The agents of the open task, as a tree of worktrees or as an inbox.

use gpui_kit::*;

use super::open_tab;
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::mono_label;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentGroup, AgentRow, AgentState, Place};

/// The body of the "Agents" section.
pub(super) fn agents(
    shell: &Shell,
    groups: &[AgentGroup],
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let st = &shell.thread;
    let inbox = prefs::agents_inbox();
    let mut list = div()
        .id("agents-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_0p5()
        .px(px(10.))
        .pb_4()
        .overflow_y_scroll();
    if groups.is_empty() {
        list = list.child(muted(tr("ui.thread.agents.none")).px(px(8.)).py_1());
    }
    if inbox {
        for row in model::agent_inbox(groups) {
            list = list.child(agent_item(shell, &row, true, cx));
        }
    } else {
        // Nothing in a worktree: a heading over the only group says nothing.
        let bare = groups.len() == 1 && groups[0].place == Place::Shared;
        for group in groups {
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
    list
}

fn agent_heading(group: &AgentGroup, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let title = group.title();
    let place = group.place.clone();
    let worktree = matches!(place, Place::Worktree(_));
    let label = div().flex_1().min_w_0().truncate().child(title.clone());
    let label = if worktree {
        label
            .font_family(theme::mono())
            .text_size(theme::text_meta())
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
            .text_size(theme::text_secondary())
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
pub(super) fn state_icon(row: &AgentRow) -> AnyElement {
    let sign =
        |name: AppIcon, color: theme::Color| icon_colored(name, ICON, color).into_any_element();
    match row.state {
        AgentState::Asks => sign(AppIcon::Asking, theme::ACCENT_TEXT_ON_SOFT),
        // Nothing runs: it does not turn.
        AgentState::Asleep => sign(AppIcon::Waiting, theme::TEXT_SUBTLE),
        AgentState::Working => div()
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
    let selected = *shell.thread.tabs().active() == Tab::Agent(row.agent.clone());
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
                open_tab(this, Tab::Agent(agent.clone()), cx);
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
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(row.age.clone()),
                    ),
            )
            .children((!line.is_empty()).then(|| {
                div()
                    .truncate()
                    .text_size(theme::text_secondary())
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
