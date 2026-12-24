//! The tab of one agent: where it is in its work, the conversation, and a box to write to it.
//! The blocks of the conversation are in `agent_talk` and `agent_tools`, the ways to move in it in
//! `agent_map` and `agent_search`.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::{AgentRef, AgentRunStatus, PlanStatus, Progress};
use jiff::Timestamp;

use super::agent_talk::{self, Reader};
use super::page_parts::{PAGE_SIDE, agent_state, column, follow, older, segment_line};
use super::reading::{self, Jump};
use super::state::message_box;
use super::{agent_controls, agent_map, agent_search, agent_waiting, agent_width, talk};
use crate::app::Shell;
use crate::screens::account_choice;
use crate::screens::background_row::background_row;
use crate::screens::conversation;
use honeypot_client::board::TaskAgent;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentState, Piece, Talk};
use honeypot_view::viewmodel;

/// Height of the line over the conversation.
const HEAD: f32 = 52.;

/// Space over each block.
const BLOCK_GAP: f32 = 18.;

/// From this far from the end, a button brings back to it.
const FAR: f32 = 200.;

pub fn render(
    shell: &mut Shell,
    row: &Row,
    id: &AgentRef,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let agent = model::find_agent(&shell.thread.runs, id).cloned();
    let state = agent_state(shell, id);
    let working = state == Some(AgentState::Working);
    let tab = Tab::Agent(id.clone());
    let worktree = agent.as_ref().and_then(|a| a.worktree.as_deref());
    let roots = model::agent_places(&shell.thread.places, id, worktree)
        .into_iter()
        .map(|place| place.path.clone())
        .collect();
    let talk = reading::read(shell, &tab, id, working, roots, window);
    // What this agent waits for, at the end of its work.
    let asks = talk::asks_of(shell, row, id, window, cx);
    // Finished, it takes the conversation up again, also when the task is closed.
    let closed = row.task.closed_at.is_some();
    if agent.is_some() {
        message_box(shell, &tab, window, cx);
    }
    let reading = &mut shell.thread.page_mut(&tab).reading;
    let hold = std::mem::take(&mut reading.hold);
    let jump = if talk.is_some() {
        reading.jump.take()
    } else {
        None
    };

    let reader = Reader {
        shell,
        tab: &tab,
        agent: id,
        working,
        now: Timestamp::now(),
    };
    let scroll = reader.page().scroll.clone();
    let mut shown = Shown::default();
    match &talk {
        None => shown.push(None, muted(tr("ui.project.loading")).into_any_element()),
        Some(talk) if reader.page().reading.only_pictures => {
            for moment in agent_talk::gallery(&reader, talk, cx) {
                shown.push(None, moment);
            }
        }
        Some(talk) => conversation_of(&reader, talk, jump, &mut shown, cx),
    }
    if !reader.page().reading.only_pictures {
        for ask in asks {
            shown.push(None, ask);
        }
        let last = talk.as_ref().filter(|_| working);
        if let Some(talk) = last {
            shown.push(None, running(&reader, talk).into_any_element());
        }
    }

    match shown.target {
        Some(ix) => {
            scroll.scroll_to_top_of_item(ix);
            // The map and the button to the end read where this draw scrolled.
            let shell = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = shell.update(cx, |_, cx| cx.notify());
            });
        }
        None if hold => {}
        None => follow(&scroll),
    }
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    let current = if left < 60. {
        talk.as_ref().and_then(|t| t.turns.last()).map(|t| t.seq)
    } else {
        shown.turn_at(scroll.top_item())
    };
    let pane = scroll.bounds().size;
    let map = talk
        .as_ref()
        .filter(|_| !reader.page().reading.only_pictures)
        .and_then(|talk| agent_map::map(&reader, talk, current, pane, cx));

    div()
        .flex()
        .flex_col()
        .size_full()
        .child(head(&reader, agent.as_ref(), state, cx))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("agent-scroll")
                        .flex()
                        .flex_col()
                        .items_center()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&scroll)
                        .children(shown.blocks)
                        .child(div().flex_none().h(px(24.))),
                )
                .children(map)
                .children((left > FAR).then(|| to_the_end(scroll, cx))),
        )
        .child(foot(&reader, agent.as_ref(), talk.as_deref(), closed, cx))
        .into_any_element()
}

/// The blocks of the page, each a child of the scrolled box: one can scroll to any of them.
#[derive(Default)]
struct Shown {
    blocks: Vec<AnyElement>,
    /// The turn of each block.
    turns: Vec<Option<u64>>,
    /// The block to go to.
    target: Option<usize>,
}

impl Shown {
    fn push(&mut self, turn: Option<u64>, block: AnyElement) {
        self.turns.push(turn);
        self.blocks.push(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w_full()
                .max_w(px(column()))
                .px(px(PAGE_SIDE))
                .pt(px(BLOCK_GAP))
                .child(block)
                .into_any_element(),
        );
    }

    /// The turn of a block; the ones without a turn go with what is before them.
    fn turn_at(&self, ix: usize) -> Option<u64> {
        let upto = &self.turns[..self.turns.len().min(ix + 1)];
        let before = upto.iter().rev().find_map(|turn| *turn);
        before.or_else(|| self.turns.iter().find_map(|turn| *turn))
    }
}

fn conversation_of(
    reader: &Reader,
    talk: &Talk,
    jump: Option<Jump>,
    shown: &mut Shown,
    cx: &mut Context<Shell>,
) {
    let reading = &reader.page().reading;
    let pieces = model::pieces(talk, &reading.opened, reading.since);
    if pieces.is_empty() && talk.is_empty() {
        shown.push(
            None,
            muted(tr("ui.thread.agent.nothing_yet")).into_any_element(),
        );
    }
    let (mut skip, mut more) = older(reader.shell, reader.tab, pieces.len(), cx);
    // The last one: the line of a folded turn holds its steps too.
    let target = jump.and_then(|jump| {
        pieces.iter().rposition(|(_, piece)| match jump {
            Jump::Block(seq) => piece.holds(seq),
            Jump::New => matches!(piece, Piece::New),
        })
    });
    if target.is_some_and(|ix| ix < skip) {
        (skip, more) = (0, None);
    }
    if let Some(more) = more {
        shown.push(None, more.into_any_element());
    }
    for (ix, (seq, piece)) in pieces.iter().enumerate().skip(skip) {
        if target == Some(ix) {
            shown.target = Some(shown.blocks.len());
        }
        let turn = talk.turns.iter().find(|turn| turn.seq == *seq);
        let view = agent_talk::piece_view(reader, turn, piece, cx);
        let view = match reader.outline(piece) {
            None => view,
            Some(color) => div()
                .relative()
                .child(
                    div()
                        .absolute()
                        .top(px(-6.))
                        .bottom(px(-6.))
                        .left(px(-10.))
                        .right(px(-10.))
                        .rounded(theme::radius())
                        .border_1()
                        .border_color(c(color)),
                )
                .child(view)
                .into_any_element(),
        };
        shown.push(Some(*seq), view);
    }
    if let Some(files) = agent_talk::files_card(reader, talk, cx) {
        shown.push(None, files.into_any_element());
    }
}

/// "Runs the tests for 42 s": what the agent does at this moment.
fn running(reader: &Reader, talk: &Talk) -> Div {
    let since = |at| viewmodel::format_span(viewmodel::seconds_since(at, reader.now));
    let text = match talk.turns.last() {
        None => tr("ui.chats.working"),
        Some(turn) => match turn.running() {
            Some(line) => trf(
                "ui.talk.running_for",
                &[("what", line.doing()), ("time", since(line.at))],
            ),
            None => match talk.waits_since() {
                Some(at) => trf("ui.talk.waits_background", &[("time", since(at))]),
                None => trf("ui.talk.thinking", &[("time", since(turn.last_sign()))]),
            },
        },
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .text_color(c(theme::RUNNING))
        .child(spinner("agent-working"))
        .child(muted(text).min_w_0().truncate())
}

fn to_the_end(scroll: ScrollHandle, cx: &mut Context<Shell>) -> Div {
    div()
        .absolute()
        .bottom(px(12.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(
            button_with_icon(
                "to-the-end",
                AppIcon::MoveDown,
                tr("ui.talk.end"),
                BtnKind::Secondary,
            )
            .rounded_full()
            .bg(c(theme::SURFACE))
            .shadow(theme::shadow_floating())
            .occlude()
            .on_click(cx.listener(move |_, _, _, cx| {
                scroll.scroll_to_bottom();
                cx.notify();
            })),
        )
}

/// What the agent is doing, its steps, and at the end of the line the pictures, the width and the
/// search.
fn head(
    reader: &Reader,
    agent: Option<&TaskAgent>,
    state: Option<AgentState>,
    cx: &mut Context<Shell>,
) -> Div {
    let status = agent.map(|agent| agent.status);
    let (color, key) = match state {
        Some(AgentState::Asleep) if status == Some(AgentRunStatus::WaitingMessage) => {
            (theme::ACCENT, "ui.talk.state.waiting_message")
        }
        Some(AgentState::Asleep) if status == Some(AgentRunStatus::WaitingSignIn) => {
            (theme::ACCENT, "ui.talk.state.waiting_sign_in")
        }
        Some(AgentState::Asks) => (theme::ACCENT, "ui.talk.state.asks"),
        Some(AgentState::Working) => (theme::RUNNING, "ui.talk.state.working"),
        Some(AgentState::Asleep) => (theme::RUNNING, "ui.talk.state.asleep"),
        Some(AgentState::Failed) => (theme::DANGER, "ui.talk.state.failed"),
        Some(AgentState::Done) => (theme::SUCCESS, "ui.talk.state.done"),
        Some(AgentState::Queued) | None => (theme::TEXT_SUBTLE, "ui.talk.state.queued"),
    };
    let page = reader.page();
    let search = agent_search::bar(reader, cx);
    let steps = agent
        .filter(|_| search.is_none())
        .and_then(|agent| steps(reader, agent, state, cx));
    let list = agent
        .and_then(|agent| agent.progress.as_ref())
        .filter(|progress| page.show_steps && !progress.steps.is_empty());
    let only_pictures = page.reading.only_pictures;
    let (tab, searched) = (reader.tab.clone(), reader.tab.clone());
    let pictures = icon_button(
        "agent-pictures",
        AppIcon::Pictures,
        tr(if only_pictures {
            "ui.talk.pictures.back"
        } else {
            "ui.talk.pictures"
        }),
        IconBtnKind::Ghost,
    )
    .aria_selected(only_pictures)
    .when(only_pictures, |b| b.bg(c(theme::SURFACE_MUTED)))
    .on_click(cx.listener(move |this, _, _, cx| {
        let reading = &mut this.thread.page_mut(&tab).reading;
        reading.only_pictures = !reading.only_pictures;
        cx.notify();
    }));
    let line = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(HEAD))
        .child(status_dot(Some(color)))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(key)),
        )
        .children(steps);
    let line = match search {
        Some(search) => line.child(search),
        None => line
            .child(div().flex_1())
            .child(pictures)
            .child(agent_width::button(reader, cx))
            .child(
                icon_button(
                    "agent-search",
                    AppIcon::Search,
                    tr("ui.talk.search"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    agent_search::open(this, &searched, window, cx)
                })),
            ),
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
        .px(px(PAGE_SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(line)
        .children(list.map(step_list))
}

/// The pieces, "Step 3 of 5, check the page". A click shows the whole list.
fn steps(
    reader: &Reader,
    agent: &TaskAgent,
    state: Option<AgentState>,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let progress = agent.progress.as_ref()?;
    // "Finished" and "step 3 of 5" would contradict each other: only the list stays, if any.
    let over = state == Some(AgentState::Done);
    if over && progress.steps.is_empty() {
        return None;
    }
    let title = match progress.total {
        _ if over => tr("ui.talk.steps"),
        Some(total) if total > 0 => trf(
            "ui.thread.agent.step_title",
            &[
                ("n", progress.current.to_string()),
                ("total", total.to_string()),
            ],
        ),
        _ => trf(
            "ui.thread.agent.step_title_open",
            &[("n", progress.current.to_string())],
        ),
    };
    let title = match &progress.step {
        Some(step) if !over => format!("{title}, {step}"),
        _ => title.to_string(),
    };
    let segments = model::step_segments(progress, state);
    let line = div()
        .id("agent-steps")
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w_0()
        .text_color(c(theme::TEXT_SUBTLE))
        .children((!segments.is_empty()).then(|| segment_line(&segments, 16., false)))
        .child(div().min_w_0().truncate().child(title));
    if progress.steps.is_empty() {
        return Some(line);
    }
    let open = reader.page().show_steps;
    let tab = reader.tab.clone();
    Some(
        focusable(line)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.talk.steps"))
            .aria_expanded(open)
            .hover(|s| s.text_color(c(theme::TEXT)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let page = this.thread.page_mut(&tab);
                page.show_steps = !page.show_steps;
                cx.notify();
            }))
            .child(div().flex_none().child(icon(
                if open {
                    AppIcon::ChevronUp
                } else {
                    AppIcon::ChevronDown
                },
                ICON_SMALL,
            ))),
    )
}

fn step_list(progress: &Progress) -> Stateful<Div> {
    div()
        .id("agent-step-list")
        .flex()
        .flex_col()
        .gap_2()
        .pb_4()
        .max_h(px(260.))
        .overflow_y_scroll()
        .children(progress.steps.iter().map(|step| {
            let (name, color) = match step.status {
                PlanStatus::Completed => (AppIcon::CircleCheck, theme::SUCCESS),
                PlanStatus::InProgress => (AppIcon::Doing, theme::RUNNING),
                PlanStatus::Pending => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(icon_colored(name, ICON, color))
                .child(div().min_w_0().child(step.title.clone()))
        }))
}

/// The background commands which run: they stay in view when the conversation is scrolled.
fn background(talk: Option<&Talk>) -> Option<Stateful<Div>> {
    let commands = talk?.background();
    (!commands.is_empty()).then(|| {
        div()
            .id("agent-background")
            .flex()
            .flex_col()
            .gap_1()
            .px(px(10.))
            .pb_2()
            .max_h(px(110.))
            .overflow_y_scroll()
            .children(
                (commands.into_iter()).map(|line| background_row("foot", line, true).flex_none()),
            )
    })
}

/// The background commands, the messages which wait, the message box, and where the agent works.
fn foot(
    reader: &Reader,
    agent: Option<&TaskAgent>,
    talk: Option<&Talk>,
    closed: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let page = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(column()))
        .px(px(PAGE_SIDE))
        .pt_2()
        .pb_3();
    let live = agent.is_some_and(|a| a.status.is_live());
    let message = reader.page().message.as_ref();
    let page = match (message, &reader.shell.thread.task) {
        (Some(message), Some(task)) => {
            let to = conversation::WriteTo::Task(task.clone(), reader.tab.clone());
            let extras = agent_controls::extras(reader, live, message, cx);
            // What writing does is said when the human is about to write.
            let hints = !message.folded();
            let over = agent.filter(|_| hints && !live && !closed);
            page.children(account_choice::of_agent(reader.shell, reader.agent, cx))
                .children(background(talk))
                .children(agent_waiting::card(reader, talk, cx))
                .children((hints && closed).then(super::home::closed_hint))
                .children(over.map(|_| muted(tr("ui.thread.agent.finished")).px(px(10.)).pb_2()))
                .child(conversation::write_box(
                    message,
                    "agent-message",
                    &to,
                    extras,
                    cx,
                ))
        }
        _ => page,
    };
    div()
        .flex()
        .flex_none()
        .justify_center()
        .child(page.children(agent.map(|agent| place_line(reader, agent))))
}

/// The project, the branch, and which agent it is.
fn place_line(reader: &Reader, agent: &TaskAgent) -> Div {
    let part = |name: AppIcon, text: String, mono: bool| {
        div()
            .flex()
            .items_center()
            .min_w_0()
            .gap_1p5()
            .child(icon_colored(name, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(mono, |d| d.font_family(theme::mono()))
                    .child(text),
            )
    };
    // The message box names the model already.
    let named = reader
        .page()
        .transcript
        .as_ref()
        .is_some_and(|t| t.conversation.controls.model && agent.status.is_live());
    let harness = agent
        .harness
        .as_deref()
        .map(model::harness_title)
        .filter(|name| !named && !name.is_empty());
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_1()
        .pt(px(10.))
        .px(px(10.))
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE));
    for place in reader.places() {
        let name = place
            .project
            .as_ref()
            .map_or_else(|| place.name.clone(), ToString::to_string);
        let branch = place.git.as_ref().and_then(|git| git.branch.clone());
        line = line
            .child(part(AppIcon::Folder, name, false))
            .children(branch.map(|branch| part(AppIcon::Branch, branch, true)));
    }
    line.children(harness.map(|name| part(AppIcon::Agent, name, false)))
}
