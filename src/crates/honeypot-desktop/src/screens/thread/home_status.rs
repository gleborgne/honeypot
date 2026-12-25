//! "Where it stands", on the first page of a task: who works and on what, the documents, the
//! changed files.

use gpui_kit::*;

use super::agent_list::state_icon;
use super::documents::{heading, notes, published};
use super::drawers;
use super::git_drawer::file_row;
use super::home_recap;
use super::open_tab;
use super::page_parts::step_rows;
use crate::app::Shell;
use crate::screens::{cut_notice, machine_notice};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, is_held_by_you};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentRow, AgentState, Facts};

/// Files listed before "show the others".
const SHORT: usize = 8;
/// Never more, a task may change thousands of files.
const MOST: usize = 200;

/// The title of a column of the page.
pub(super) fn column_title(text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(40.))
        .text_size(theme::text_heading())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// A heading with how many things are under it.
fn counted(title: SharedString, count: usize) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(heading(title))
        .children((count > 0).then(|| muted(count.to_string())))
}

/// The agents that are not finished: those at work, then those that wait for something.
fn alive(shell: &Shell, row: &Row) -> (Vec<AgentRow>, Vec<AgentRow>) {
    drawers::agent_groups(shell, row)
        .into_iter()
        .flat_map(|group| group.rows)
        .filter(AgentRow::is_live)
        .partition(|agent| agent.state == AgentState::Working)
}

/// Agents under a heading; nothing without an agent.
fn agent_cards(
    shell: &Shell,
    row: &Row,
    title: &'static str,
    agents: &[AgentRow],
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if agents.is_empty() {
        return None;
    }
    let still = cut_notice::open_cut(shell).is_some();
    let held = is_held_by_you(row);
    let mut cards = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(counted(tr(title), agents.len()));
    for agent in agents {
        cards = cards.child(agent_card(agent, still, held, cx));
    }
    Some(cards)
}

/// "At work", then "Waiting": an agent that waits is never under the first.
fn both(
    shell: &Shell,
    row: &Row,
    (working, waiting): &(Vec<AgentRow>, Vec<AgentRow>),
    cx: &mut Context<Shell>,
) -> Div {
    let working = agent_cards(shell, row, "ui.thread.status.working", working, cx);
    let waiting = agent_cards(shell, row, "ui.board.group.waiting", waiting, cx);
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .children(working)
        .children(waiting)
}

/// The agents at work, in short, or what was done, under a conversation that has no column beside
/// it.
pub(super) fn live(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    // The last words of an agent are in the conversation just above.
    if let Some(recap) = home_recap::of(shell, row).filter(|r| r.document.is_some()) {
        return Some(home_recap::recap(shell, recap, cx));
    }
    let mut agents = alive(shell, row);
    if agents.0.is_empty() && agents.1.is_empty() {
        return None;
    }
    for agent in agents.0.iter_mut().chain(&mut agents.1) {
        // Its words are in the conversation just above.
        agent.last = None;
        agent.facts.shorten();
    }
    Some(both(shell, row, &agents, cx))
}

pub(super) fn status(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let recap = home_recap::of(shell, row).filter(|_| shell.thread.ready);
    let shown = recap.as_ref().and_then(|r| r.document.clone());
    let now = match recap {
        Some(recap) => home_recap::recap(shell, recap, cx),
        None => working(shell, row, cx),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(26.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    column_title(tr("ui.thread.status"))
                        .justify_between()
                        .gap_2()
                        .children(machine_notice::seen_at(shell)),
                )
                .child(now),
        )
        .children(steps(row))
        .children(published(shell, shown.as_deref(), cx))
        .children(changes(shell, cx))
        .children(notes(shell, cx))
}

/// The steps of the task by name: the items of its plans, or what its agent announced.
fn steps(row: &Row) -> Option<Div> {
    let progress = row.task.progress.as_ref()?;
    if progress.steps.is_empty() {
        return None;
    }
    let count = trf(
        "ui.thread.done_of",
        &[
            ("done", progress.done.to_string()),
            ("total", progress.total.to_string()),
        ],
    );
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .child(heading(tr("ui.talk.steps")))
                    .child(muted(count)),
            )
            .child(
                div()
                    .id("task-steps")
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .child(step_rows(&progress.steps)),
            ),
    )
}

fn working(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let agents = alive(shell, row);
    if agents.0.is_empty() && agents.1.is_empty() {
        return div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(heading(tr("ui.thread.status.working")))
            .child(muted(tr("ui.thread.status.quiet")));
    }
    both(shell, row, &agents, cx)
}

/// An agent of the task: its name, its step, its last words. A click opens its work.
fn agent_card(row: &AgentRow, still: bool, held: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let agent = row.agent.clone();
    focusable(
        div()
            .id(SharedString::from(format!(
                "status-{}-{}",
                agent.execution, agent.agent
            )))
            .flex()
            .items_start()
            .gap(px(10.))
            .px(px(14.))
            .py(px(12.))
            .rounded(theme::radius())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.title.clone())
            .hover(|s| s.border_color(c(theme::PANE_LINE)))
            .on_click(cx.listener(move |this, _, _, cx| {
                open_tab(this, Tab::Agent(agent.clone()), cx);
            })),
    )
    .child(
        div()
            .flex_none()
            .mt(px(2.))
            .child(state_icon(row, still, held)),
    )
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(row.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(row.age.clone()),
                    ),
            )
            .children((!row.line.is_empty()).then(|| {
                div()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(row.line.clone())
            }))
            .children(facts(&row.facts))
            .children(
                row.last
                    .clone()
                    .map(|last| muted(last).line_clamp(2).text_ellipsis()),
            ),
    )
}

/// What the agent does, as its events show it: smaller than what it announced itself.
fn facts(facts: &Facts) -> Option<Div> {
    let line = |text: String| {
        div()
            .min_w_0()
            .truncate()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    };
    let doing = facts.doing.iter().map(|doing| {
        div()
            .flex()
            .items_baseline()
            .gap_2()
            .child(line(doing.text.clone()).flex_1())
            .child(line(doing.time.clone()).flex_none())
    });
    let more = (facts.more > 0).then(|| line(trn("ui.thread.pulse.more", facts.more).to_string()));
    let check = facts.check.as_ref().map(|(passed, text)| {
        let text = line(text.clone());
        if *passed {
            text
        } else {
            text.text_color(c(theme::DANGER))
        }
    });
    let lines: Vec<Div> = doing
        .chain(more)
        .chain(facts.still.clone().map(line))
        .chain(facts.quiet.clone().map(line))
        .chain(facts.requests.clone().map(line))
        .chain((facts.overdue.clone()).map(|late| line(late).text_color(c(theme::DANGER))))
        .chain((facts.shared.clone()).map(|same| line(same).text_color(c(theme::DANGER))))
        .chain(facts.files.clone().map(line))
        .chain(check)
        .collect();
    (!lines.is_empty()).then(|| div().flex().flex_col().gap_0p5().py_0p5().children(lines))
}

/// The files changed and not committed; a click opens the changes.
fn changes(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let files = model::changed_files(&shell.thread.places);
    if files.is_empty() {
        return None;
    }
    let whole = shell.thread.page(&Tab::Home).show_files;
    let limit = if whole { MOST } else { SHORT };
    let mut list = card().py(px(6.));
    for (ix, (place, file)) in files.iter().take(limit).enumerate() {
        list = list.child(file_row(shell, &place.id, ix, file, cx));
    }
    let hidden = files.len().saturating_sub(limit);
    if hidden > 0 && whole {
        list = list.child(muted(trn("ui.thread.git.more", hidden)).px(px(14.)).py_1());
    } else if hidden > 0 {
        let label = trn("ui.thread.git.show_more", hidden);
        list = list.child(
            focusable(
                div()
                    .id("status-more-files")
                    .flex()
                    .items_center()
                    .h(px(30.))
                    .mx(px(6.))
                    .px(px(8.))
                    .rounded(theme::radius_small())
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.thread.page_mut(&Tab::Home).show_files = true;
                        cx.notify();
                    })),
            )
            .child(label),
        );
    }
    let title = counted(tr("ui.thread.git.pile.files"), files.len());
    Some(div().flex().flex_col().gap_3().child(title).child(list))
}
