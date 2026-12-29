//! The agents of the open task, as a tree of worktrees or as an inbox.

use gpui_kit::*;
use jiff::Timestamp;

use super::agent_name::{self, Spot};
use super::{drawers, open_tab, show_review};
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::mono_label;
use crate::screens::cut_notice;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentGroup, AgentRow, AgentState, Place};

/// Around the rows: their background shows under the pointer.
const LIST_SIDE: f32 = 8.;
/// In a row, so that its sign is under the title of the column. The row has a border too.
const ROW_SIDE: f32 = drawers::SIDE - LIST_SIDE - 1.;
/// The square of a sign.
const SIGN: f32 = 28.;

/// The body of the "Agents" section.
pub(super) fn agents(
    shell: &Shell,
    groups: &mut Vec<AgentGroup>,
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
        .px(px(LIST_SIDE))
        .pb_4()
        .overflow_y_scroll();
    if groups.is_empty() {
        list = list.child(muted(tr("ui.thread.agents.none")).px(px(8.)).py_1());
    }
    let archive = prefs::with_agent_archive(|saved| model::take_archived(groups, saved));
    if inbox {
        for row in model::agent_inbox(groups) {
            list = list.child(agent_item(shell, &row, true, false, cx));
        }
    }
    // Both views keep the archive at the bottom, folded by default.
    let tree = groups.iter().filter(|_| !inbox);
    for group in tree.chain(archive.iter()) {
        let archived = group.place == Place::Archived;
        let bare = groups.len() == 1 && group.place == Place::Shared;
        let open = bare || group.starts_folded() == st.toggled.contains(&group.place);
        if !bare {
            list = list.child(agent_heading(group, open, cx));
        }
        if open {
            let place = archived || group.place == Place::Finished;
            for row in &group.rows {
                list = list.child(agent_item(shell, row, place, archived, cx));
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
            .px(px(ROW_SIDE + 1.))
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
/// `still`: nobody knows whether it goes on, nothing turns. `held`: nothing goes on in the task
/// without the human; only then is the agent that asks amber.
pub(super) fn state_icon(row: &AgentRow, still: bool, held: bool) -> AnyElement {
    if row.circles {
        return icon_colored(AppIcon::InCircles, ICON, theme::DANGER).into_any_element();
    }
    let sign =
        |name: AppIcon, color: theme::Color| icon_colored(name, ICON, color).into_any_element();
    match row.state {
        AgentState::Asks if held => sign(AppIcon::Asking, theme::ACCENT_TEXT_ON_SOFT),
        AgentState::Asks => sign(AppIcon::Asking, theme::TEXT_STRONG_MUTED),
        // Nothing runs: it does not turn.
        AgentState::Asleep => sign(AppIcon::Waiting, theme::TEXT_SUBTLE),
        AgentState::Working if still => sign(AppIcon::Doing, theme::TEXT_SUBTLE),
        AgentState::Working => div()
            .text_color(c(theme::RUNNING))
            .child(spinner(SharedString::from(format!(
                "agent-spin-{}-{}",
                row.agent.execution, row.agent.agent
            ))))
            .into_any_element(),
        AgentState::Queued => sign(AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        AgentState::Done => sign(AppIcon::Check, theme::SUCCESS),
        AgentState::Failed if row.reviewer => sign(AppIcon::CircleX, theme::DANGER),
        AgentState::Failed => sign(AppIcon::CircleAlert, theme::DANGER),
        AgentState::Cut => sign(AppIcon::Stop, theme::TEXT_SUBTLE),
    }
}

/// The sign of an agent that asks or that works stands in a square: the eye finds them first.
fn sign_square(row: &AgentRow, still: bool) -> Div {
    let place = div().flex().flex_none().items_center().justify_center();
    let square = |back: theme::Color| place_square().bg(c(back));
    match row.state {
        _ if row.circles => square(theme::DANGER_BG).child(state_icon(row, still, true)),
        AgentState::Asks => {
            square(theme::HONEY).child(icon_colored(AppIcon::Asking, ICON, theme::ON_ACCENT))
        }
        AgentState::Working if !still => {
            square(theme::RUNNING_BG).child(state_icon(row, still, true))
        }
        AgentState::Asleep => square(theme::SURFACE_MUTED).child(state_icon(row, still, true)),
        _ => place
            .w(px(SIGN))
            .mt(px(3.5))
            .child(state_icon(row, still, true)),
    }
}

fn place_square() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(SIGN))
        .rounded(theme::radius_small())
}

/// `place`: say in which worktree it works.
fn agent_item(
    shell: &Shell,
    row: &AgentRow,
    place: bool,
    archived: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let selected = *shell.thread.tabs().active() == Tab::Agent(row.agent.clone());
    let asks = row.state == AgentState::Asks;
    let ink = super::page_parts::agent_ink(row.state).filter(|_| selected);
    let muted = ink.map_or(theme::TEXT_SUBTLE, |i| i.muted);
    let cut = cut_notice::open_cut(shell);
    let sign = sign_square(row, cut.is_some());
    let agent = row.agent.clone();
    let worktree = row.worktree.clone().filter(|_| place);
    // The mailbox shows the last words of an agent; the tree, what it does.
    let line = match &row.last {
        _ if cut.is_some() && row.state == AgentState::Working => cut
            .map(|known| known.working(Timestamp::now()))
            .unwrap_or_default(),
        Some(last) if prefs::agents_inbox() && !asks => last.clone(),
        _ => row.line.clone(),
    };
    let reviewer = row.reviewer;
    let naming = agent_name::field(shell, &agent, Spot::List, cx);
    // The review of the work is not a conversation: its row keeps its title. The pencil shows
    // under the pointer, over the end of the row, so that it takes no room from the names.
    let group = SharedString::from(format!("agent-row-{}-{}", agent.execution, agent.agent));
    let pencil = (!reviewer && naming.is_none()).then(|| {
        agent_name::pencil(&agent, Spot::List, SIGN, cx)
            .absolute()
            .right_1()
            .bottom_1()
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .focus_visible(|s| theme::focus_ring(s).opacity(1.))
    });
    let mut item = focusable(
        div()
            .id(SharedString::from(format!(
                "agent-{}-{}",
                agent.execution, agent.agent
            )))
            .group(group)
            .relative()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(10.))
            .px(px(ROW_SIDE))
            .py(px(8.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.title.clone())
            .on_click(cx.listener(move |this, _, _, cx| match reviewer {
                true => show_review(this, cx),
                false => open_tab(this, Tab::Agent(agent.clone()), cx),
            })),
    )
    .child(sign)
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(match naming {
                        Some(field) => field.into_any_element(),
                        None => {
                            let title =
                                div().flex_1().min_w_0().truncate().child(row.title.clone());
                            let title = if row.is_live() {
                                title.font_weight(FontWeight::SEMIBOLD)
                            } else {
                                title
                            };
                            title.into_any_element()
                        }
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_size(theme::text_meta())
                            .text_color(c(muted))
                            .child(row.age.clone()),
                    ),
            )
            .children((!line.is_empty()).then(|| {
                div()
                    .line_clamp(2)
                    .text_ellipsis()
                    .text_size(theme::text_secondary())
                    .text_color(c(match row.state {
                        AgentState::Failed => theme::DANGER,
                        AgentState::Asks if !selected => theme::TEXT_STRONG_MUTED,
                        _ => muted,
                    }))
                    .child(line)
            }))
            .children(worktree.map(|name| mono_label(name).text_color(c(muted)))),
    );
    item = item.children(pencil);
    if !row.is_live() {
        let agent = row.agent.clone();
        let (icon, label) = if archived {
            (AppIcon::Reopen, "ui.thread.agents.restore")
        } else {
            (AppIcon::Archive, "ui.thread.agents.archive")
        };
        let id = SharedString::from(format!("archive-{}-{}", agent.execution, agent.agent));
        item = item.child(
            square_button(id, icon, vec![tr(label)], SquareKind::Ghost)
                .size(px(SIGN))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    prefs::set_agent_archived(&agent, !archived);
                    cx.notify();
                })),
        );
    }
    if reviewer {
        item = with_tooltip(item, tr("ui.agent_review.agent.open"));
    }
    if let Some(ink) = ink {
        item.bg(c(ink.bg))
            .text_color(c(ink.text))
            .border_2()
            .border_color(c(ink.text))
    } else if selected {
        item.border_color(c(theme::TEXT)).bg(c(theme::SURFACE))
    } else if asks {
        item.bg(c(theme::YOUR_TURN_BG))
    } else {
        item.hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}
