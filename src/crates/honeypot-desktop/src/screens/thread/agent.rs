//! The tab of one agent: where it is in its work, the conversation, and a box to write to it.
//! The blocks of the conversation are in `agent_talk` and `agent_tools`, the ways to move in it in
//! `agent_map` and `agent_search`.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::{AgentRef, AgentRunStatus, Progress};

use super::agent_name::{self, Spot};
use super::agent_talk::{self, Reader};
use super::history;
use super::page_parts::{PAGE_SIDE, agent_ink, agent_state, column, follow, step_rows, told_agent};
use super::reading::{self, Jump};
use super::state::message_box;
use super::{agent_controls, agent_map, agent_search, agent_waiting, agent_width, talk};
use crate::app::Shell;
use crate::screens::account_choice;
use crate::screens::background_row::background_row;
use crate::screens::{conversation, cut_notice, machine_notice};
use honeypot_client::board::TaskAgent;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, at_work, is_held_by_you};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, AgentRow, AgentState, Piece, Talk};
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
    let told = told_agent(shell, row, id);
    // A tool of its turn may run while it waits: what turns beside a tool follows its run.
    let working = agent_state(shell, id) == Some(AgentState::Working);
    let tab = Tab::Agent(id.clone());
    let worktree = agent.as_ref().and_then(|a| a.worktree.as_deref());
    let roots = model::agent_places(&shell.thread.places, id, worktree)
        .into_iter()
        .map(|place| place.path.clone())
        .collect();
    let talk = reading::read(shell, &tab, id, working, roots, window, cx);
    // What this agent waits for, at the end of its work.
    let asks = talk::asks_of(shell, row, id, window, cx);
    // Finished, it takes the conversation up again, also when the task is closed.
    let closed = row.task.closed_at.is_some();
    if agent.is_some() {
        message_box(shell, &tab, window, cx);
        if std::mem::take(&mut shell.thread.page_mut(&tab).focus_on_arrival)
            && shell.thread.tabs().active() == &tab
            && let Some(message) = &shell.thread.page(&tab).message
        {
            message.input.focus_handle(cx).focus(window, cx);
        }
    }
    let reading = &mut shell.thread.page_mut(&tab).reading;
    let hold = std::mem::take(&mut reading.hold);
    let jump = if talk.is_some() {
        reading.jump.take()
    } else {
        None
    };

    // A jump says itself where to be.
    if jump.is_none()
        && let Some(talk) = &talk
    {
        history::follow_reader(shell, &tab, talk, cx);
    }
    let reading = &mut shell.thread.page_mut(&tab).reading;

    let timing = reading
        .history
        .opened
        .filter(|_| !reading.history.painted && talk.as_ref().is_some_and(|t| !t.turns.is_empty()));
    if timing.is_some() {
        reading.history.painted = true;
    }
    let reader = Reader {
        shell,
        tab: &tab,
        agent: id,
        // While nothing is known any more, nothing turns.
        working: working && !cut_notice::open_is_quiet(shell),
        now: shell.store.scene().now,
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
    let going = agent_waiting::going(&reader);
    if !shown.later && !agent_waiting::queues(&reader) {
        for message in &going {
            shown.push(None, agent_talk::going(&reader, message, cx));
        }
    }
    if !reader.page().reading.only_pictures && !shown.later {
        for ask in asks {
            shown.push(None, ask);
        }
        // Nobody knows what the agent does while its machine is silent.
        let known = working && !cut_notice::open_is_quiet(reader.shell);
        // What it asks is already there, just above.
        let asks = told.as_ref().is_some_and(|a| a.state == AgentState::Asks);
        let last = talk.as_ref().filter(|_| known && !asks);
        if let Some(talk) = last {
            let now = running(&reader, talk, told.as_ref());
            shown.push(None, now.into_any_element());
        }
        if let Some(cut) = machine_notice::nothing_since(reader.shell) {
            shown.push(None, cut.into_any_element());
        }
    }

    match shown.target {
        Some(ix) => {
            scroll.scroll_to_top_of_item(ix);
            // The map and the button to the end read where this draw scrolled.
            let shell = cx.weak_entity();
            let (within, moved) = (shown.within, scroll.clone());
            window.on_next_frame(move |_, cx| {
                if within != px(0.) {
                    let at = moved.offset();
                    moved.set_offset(point(at.x, at.y - within));
                }
                let _ = shell.update(cx, |_, cx| cx.notify());
            });
        }
        None if hold => {}
        None => follow(&scroll),
    }
    let left = f32::from(scroll.max_offset().y) + f32::from(scroll.offset().y);
    let current = if !shown.later && left < 60. {
        talk.as_ref().and_then(|t| t.turns.last()).map(|t| t.seq)
    } else {
        shown.turn_at(scroll.top_item())
    };
    let pane = scroll.bounds().size;
    let map = talk
        .as_ref()
        .filter(|_| !reader.page().reading.only_pictures)
        .and_then(|talk| agent_map::map(&reader, talk, current, pane, cx));

    let wheel = tab.clone();
    let marker = timing.map(|(opening, start)| {
        let id = id.clone();
        let controls = reader.page().transcript.is_some() && agent.is_some();
        canvas(
            |_, _, _| (),
            move |_, (), _, _| {
                eprintln!(
                    "thread_paint opening={opening} run={} agent={} controls={} elapsed_us={}",
                    id.execution,
                    id.agent,
                    controls,
                    start.elapsed().as_micros()
                );
            },
        )
        .absolute()
        .inset_0()
    });
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(head(&reader, row, agent.as_ref(), told.as_ref(), cx))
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
                        .on_scroll(cx.listener(move |shell, event, _, cx| {
                            history::scroll(shell, &wheel, event, cx)
                        }))
                        .children(shown.blocks)
                        .child(div().flex_none().h(px(24.))),
                )
                .children(marker)
                .children(map)
                .children((shown.later || left > FAR).then(|| to_the_end(scroll, tab.clone(), cx))),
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
    /// How much of it is above the page: the reader was in the middle of it.
    within: Pixels,
    later: bool,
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

    // The last one: the line of a folded turn holds its steps too.
    let target = jump.and_then(|jump| {
        pieces.iter().rposition(|(_, piece)| match jump {
            Jump::Block(seq) => piece.holds(seq),
            Jump::New => matches!(piece, Piece::New),
        })
    });
    let h = &reading.history;
    let mut viewport = h.viewport.borrow_mut();
    let scroll = &reader.page().scroll;
    let first = scroll.bounds_for_item(viewport.anchor(scroll.top_item()));
    let (range, restore) = viewport.select(&pieces, target, scroll, h.older);
    shown.target = restore;
    if let Some(first) = first.filter(|_| restore.is_some()) {
        shown.within = scroll.bounds().top() - scroll.offset().y - first.top();
    }
    shown.later = viewport.later;
    // They come by themselves as the reader goes up (`history::follow_reader`).
    if range.start == 0 && h.older && h.waits {
        let tab = reader.tab.clone();
        let more = button("show-older", tr("ui.talk.show_older"), BtnKind::Secondary)
            .on_click(cx.listener(move |shell, _, _, cx| history::advance(shell, &tab, true, cx)));
        let more = div().flex().justify_center().child(more);
        shown.push(None, more.into_any_element());
    } else if range.start > 0 || h.older {
        let coming = div()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(spinner("older-coming"))
            .child(tr("ui.thread.older_coming"));
        shown.push(None, coming.into_any_element());
    }
    for ix in range {
        let (seq, piece) = &pieces[ix];
        if target == Some(ix) {
            shown.target = Some(shown.blocks.len());
        }
        let turn = reading.turns.get(seq).map(|&ix| &talk.turns[ix]);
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
    if shown.later {
        return;
    }
    if let Some(files) = agent_talk::files_card(reader, talk, cx) {
        shown.push(None, files.into_any_element());
    }
}

/// "Runs the tests for 42 s": what the agent does at this moment, or what it waits for.
fn running(reader: &Reader, talk: &Talk, told: Option<&AgentRow>) -> Div {
    let line = div().flex().items_center().gap(px(10.));
    if let Some(told) = told.filter(|told| told.state == AgentState::Asleep) {
        return line
            .child(icon_colored(AppIcon::Waiting, ICON, theme::TEXT_SUBTLE))
            .child(muted(told.line.clone()).min_w_0().truncate());
    }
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
    line.text_color(c(theme::RUNNING))
        .child(spinner("agent-working"))
        .child(muted(text).min_w_0().truncate())
}

fn to_the_end(scroll: ScrollHandle, tab: Tab, cx: &mut Context<Shell>) -> Div {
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
            .on_click(cx.listener(move |shell, _, _, cx| {
                *shell
                    .thread
                    .page_mut(&tab)
                    .reading
                    .history
                    .viewport
                    .get_mut() = Default::default();
                scroll.scroll_to_bottom();
                cx.notify();
            })),
        )
}

/// What the agent is doing, its steps, and at the end of the line the pictures, the width and the
/// search.
fn head(
    reader: &Reader,
    row: &Row,
    agent: Option<&TaskAgent>,
    told: Option<&AgentRow>,
    cx: &mut Context<Shell>,
) -> Div {
    let status = agent.map(|agent| agent.status);
    let state = told.map(|told| told.state);
    let ink = state.and_then(agent_ink);
    // Amber only when nothing goes on in the task without the human.
    let held = is_held_by_you(row) || at_work(&row.task) == 0;
    let asking = if held {
        theme::ACCENT
    } else {
        theme::TEXT_SUBTLE
    };
    let (color, key) = match state {
        Some(AgentState::Asleep) if status == Some(AgentRunStatus::WaitingMessage) => {
            (asking, "ui.talk.state.waiting_message")
        }
        Some(AgentState::Asleep) if status == Some(AgentRunStatus::WaitingSignIn) => {
            (asking, "ui.talk.state.waiting_sign_in")
        }
        Some(AgentState::Asks) => (asking, "ui.talk.state.asks"),
        Some(AgentState::Working) => (theme::RUNNING, "ui.talk.state.working"),
        Some(AgentState::Asleep) => (theme::TEXT_SUBTLE, "ui.talk.state.asleep"),
        Some(AgentState::Failed) => (theme::DANGER, "ui.talk.state.failed"),
        Some(AgentState::Cut) => (theme::TEXT_SUBTLE, "ui.talk.state.cut"),
        Some(AgentState::Done) => (theme::SUCCESS, "ui.talk.state.done"),
        Some(AgentState::Queued) | None => (theme::TEXT_SUBTLE, "ui.talk.state.queued"),
    };
    // Its run goes on, but it waits: for what, in the words of the Board.
    let words = match told {
        Some(told) if told.state == AgentState::Asks && !told.age.is_empty() => {
            trf("ui.talk.state.asks_for", &[("time", told.age.clone())])
        }
        Some(told)
            if told.state == AgentState::Asleep && status == Some(AgentRunStatus::Running) =>
        {
            told.line.clone().into()
        }
        _ => tr(key),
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
    .when_some(ink, |b, ink| b.text_color(c(ink.text)))
    .aria_selected(only_pictures)
    .when(only_pictures, |b| {
        b.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
    })
    .on_click(cx.listener(move |this, _, _, cx| {
        let reading = &mut this.thread.page_mut(&tab).reading;
        reading.only_pictures = !reading.only_pictures;
        cx.notify();
    }));
    let has_steps = steps.is_some();
    let naming = agent_name::field(reader.shell, reader.agent, Spot::Page, cx);
    let pencil = (agent.is_some() && naming.is_none()).then(|| {
        agent_name::pencil(reader.agent, Spot::Page, 36., cx)
            .when_some(ink, |b, ink| b.text_color(c(ink.text)))
    });
    let line = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(HEAD))
        .flex_wrap()
        .when_some(ink, |line, ink| line.bg(c(ink.bg)))
        .px(px(PAGE_SIDE))
        .when(ink.is_none(), |line| line.child(status_dot(Some(color))))
        .child(
            div()
                .min_w_0()
                .font_family(theme::display())
                .text_size(theme::text_title())
                .when_some(ink, |d, ink| d.text_color(c(ink.text)))
                .font_weight(FontWeight::SEMIBOLD)
                .child(words),
        )
        .children(naming.map(|field| {
            let field = field.flex_none().w(px(300.)).rounded(theme::radius_small());
            field.bg(c(theme::SURFACE)).text_color(c(theme::TEXT))
        }))
        .children(steps);
    let line = match search {
        Some(search) => line.child(
            search
                .min_w(px(330.))
                .bg(c(theme::SURFACE))
                .rounded(theme::radius_small()),
        ),
        None => line
            .when(!has_steps, |line| line.child(div().flex_1()))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(10.))
                    .children(pencil)
                    .child(pictures)
                    .child(agent_width::button(reader, ink.map(|i| i.text), cx))
                    .child(
                        icon_button(
                            "agent-search",
                            AppIcon::Search,
                            tr("ui.talk.search"),
                            IconBtnKind::Ghost,
                        )
                        .when_some(ink, |b, ink| b.text_color(c(ink.text)))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                agent_search::open(this, &searched, window, cx)
                            },
                        )),
                    ),
            ),
    };
    div()
        .flex()
        .flex_none()
        .flex_col()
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
    let over = progress.finished || state == Some(AgentState::Done);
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
    use honeypot_view::board::{HeadTone, agent_squares};
    let squares = agent_squares(progress, state);
    let tone = match state {
        Some(AgentState::Working) => HeadTone::Going,
        Some(AgentState::Asks) => HeadTone::Yours,
        _ => HeadTone::Quiet,
    };
    let ink = state.and_then(agent_ink);
    let line = div()
        .id("agent-steps")
        .flex()
        .flex_1()
        .items_center()
        .gap(px(10.))
        .min_w(px(210.))
        .text_color(c(ink.map_or(theme::TEXT_SUBTLE, |i| i.muted)))
        .children((!squares.is_empty()).then(|| super::step_squares::agent_steps(&squares, tone)))
        .child(div().min_w_0().child(title));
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
            .hover(|s| s.text_color(c(ink.map_or(theme::TEXT, |i| i.text))))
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
        .px(px(PAGE_SIDE))
        .pt_2()
        .pb_4()
        .max_h(px(260.))
        .overflow_y_scroll()
        .child(step_rows(&progress.steps))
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
            let mut extras = agent_controls::extras(reader, message, cx);
            extras.kept = cut_notice::kept(reader.shell);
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
        .is_some_and(|t| t.conversation.controls.model);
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
