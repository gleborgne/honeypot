//! The conversation of a task, as in a messenger: what the concierge and the agents said in
//! bubbles at left, the human at right; the documents, the questions with their answers.

use gpui_kit::*;
use honeypot_core::event::Attachment;
use honeypot_core::projection::ProposalResolution;
use honeypot_core::{Actor, AgentRef, ExecutionId, TaskUpdateKind};
use jiff::Timestamp;

use super::ask_card::{Ask, Layout, decision_view, in_talk, question};
use super::{open_tab, page_parts::column, spoken::spoken};
use crate::app::Shell;
use crate::screens::board::proposal_view;
use crate::screens::conversation::{self, Going};
use honeypot_client::{AttachmentSource, Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Block};
use honeypot_view::viewmodel::ImageRef;

/// Widest line of text: shorter than the cards around it.
fn text_width() -> f32 {
    column() - 136.
}

/// "The task, 9:14", then what was said.
fn said(who: String, stamp: &str) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(format!("{who}, {stamp}"))
}

/// What is said, in its bubble: at left to the human, at right by the human. The corner next to
/// the name is sharp.
fn bubble(mine: bool) -> Div {
    let bubble = div()
        .max_w(px(text_width()))
        .min_w_0()
        .px_4()
        .py(px(10.))
        .rounded(theme::radius_section())
        .text_size(theme::text_lead());
    if mine {
        bubble
            .rounded_tr(theme::radius_tiny())
            .bg(c(theme::BUBBLE_YOU))
    } else {
        bubble.rounded_tl(theme::radius_tiny()).bg(c(theme::BUBBLE))
    }
}

fn text_of(shell: &Shell, id: &str, text: &str, cx: &mut Context<Shell>) -> Div {
    bubble(false).child(spoken(shell, format!("say-{id}"), text, cx).text_size(theme::text_lead()))
}

fn stack() -> Div {
    div().flex().flex_col().items_start().min_w_0().gap_1p5()
}

/// The place of a bubble or of a card: it takes the width of its words, never more than the page
/// has. Straight in a `stack`, a long line would push it out of a small window.
fn fitted(content: impl IntoElement) -> Div {
    div().flex().w_full().min_w_0().child(content)
}

/// Something said to the human: the sign of who speaks, the name and the time, then the bubble.
fn to_you(sign: AppIcon, who: impl IntoElement, content: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(10.))
        .w_full()
        // A gap at the other side: one sees at once who speaks.
        .pr(px(40.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .mt(px(22.))
                .size(px(32.))
                .rounded_full()
                .bg(c(theme::SURFACE_MUTED))
                .child(icon_colored(sign, ICON_SMALL, theme::TEXT_STRONG_MUTED)),
        )
        .child(stack().flex_1().child(who).child(fitted(content)))
}

/// Something the human said, at right.
fn from_you(who: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_1p5()
        .w_full()
        .pl(px(82.))
        .child(who)
}

/// "Audit, 9:14": a click on the name opens the work of the agent.
fn agent_said(
    id: &str,
    shell: &Shell,
    agent: &AgentRef,
    stamp: &str,
    cx: &mut Context<Shell>,
) -> Div {
    let title = model::agent_title(&shell.thread.runs, agent);
    let agent = agent.clone();
    div()
        .flex()
        .max_w_full()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(
            focusable(
                div()
                    .id(SharedString::from(format!("from-{id}")))
                    .min_w_0()
                    .truncate()
                    .rounded(theme::radius_small())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .cursor_pointer()
                    .role(Role::Link)
                    .aria_label(title.clone())
                    .hover(|s| s.underline())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        open_tab(this, Tab::Agent(agent.clone()), cx);
                    })),
            )
            .child(title),
        )
        .child(div().flex_none().child(format!(", {stamp}")))
}

pub(super) fn block_view(
    shell: &mut Shell,
    row: &Row,
    block: Block,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match block {
        Block::Event { text, alert, .. } => div()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .text_size(theme::text_secondary())
            .text_color(c(if alert {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            }))
            .children(alert.then(|| icon(AppIcon::CircleAlert, ICON_SMALL)))
            .child(div().min_w_0().child(text))
            .into_any_element(),
        Block::Human {
            id,
            text,
            stamp,
            files,
            execution,
            to,
            waiting,
            ..
        } => human(shell, &id, text, &stamp, &files, execution, to, waiting, cx).into_any_element(),
        Block::Concierge { id, text, stamp } => to_you(
            AppIcon::Concierge,
            said(tr("ui.thread.concierge").into(), &stamp),
            text_of(shell, &id, &text, cx),
        )
        .into_any_element(),
        Block::Agent {
            id,
            from,
            text,
            stamp,
        } => to_you(
            AppIcon::Agent,
            agent_said(&id, shell, &from, &stamp, cx),
            text_of(shell, &id, &text, cx),
        )
        .into_any_element(),
        Block::Update {
            id,
            from,
            kind,
            label,
            text,
            earlier,
            stamp,
        } => {
            let (sign, color) = match kind {
                TaskUpdateKind::Milestone => (AppIcon::CircleCheck, theme::SUCCESS),
                TaskUpdateKind::Warning => (AppIcon::Failure, theme::DANGER),
                TaskUpdateKind::Finding => (AppIcon::Search, theme::TEXT_STRONG_MUTED),
            };
            let head = div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(theme::text_secondary())
                .child(icon_colored(sign, ICON_SMALL, color))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                .children(earlier.map(|n| {
                    div()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(format!("· {n}"))
                }));
            to_you(
                AppIcon::Agent,
                agent_said(&id, shell, &from, &stamp, cx),
                stack().child(head).child(text_of(shell, &id, &text, cx)),
            )
            .into_any_element()
        }
        Block::Document {
            id,
            name,
            title,
            summary,
            by,
            stamp,
        } => {
            let points = shell
                .thread
                .documents
                .iter()
                .find(|d| d.name == name)
                .map_or(0, |d| d.counts.total);
            let line = if points > 0 {
                trn("ui.thread.document.points", points).to_string()
            } else {
                summary
            };
            let (sign, who) = match &by {
                Actor::Agent(agent) => (AppIcon::Agent, agent_said(&id, shell, agent, &stamp, cx)),
                _ => (AppIcon::FileRead, said(tr("ui.thread.task").into(), &stamp)),
            };
            to_you(sign, who, document_card(&id, name, title, line, cx)).into_any_element()
        }
        ask @ Block::Ask { .. } => ask_view(shell, row, ask, Layout::default(), &[], window, cx),
        Block::Answered {
            id,
            prompt,
            answer,
            by,
            source,
            stamp,
        } => {
            let mine = by == Actor::Human;
            // The question first, as a quote: one reads what the answer is about.
            let quote = |part: &str, text: String| {
                div()
                    .pl_3()
                    .border_l_2()
                    .border_color(c(theme::PANE_LINE))
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .line_clamp(3)
                    .text_ellipsis()
                    .child(selectable(format!("{part}-{id}"), text))
            };
            let content = bubble(mine)
                .id(SharedString::from(format!("answered-{id}")))
                .flex()
                .flex_col()
                .gap_2()
                .child(quote("asked", prompt))
                .child(selectable(format!("answer-{id}"), answer).font_weight(FontWeight::MEDIUM))
                .children(source.filter(|s| !s.is_empty()).map(|s| quote("source", s)));
            match by {
                Actor::Human => from_you(said(tr("ui.thread.you").into(), &stamp))
                    .child(fitted(content).justify_end())
                    .into_any_element(),
                Actor::Concierge => to_you(
                    AppIcon::Concierge,
                    said(tr("ui.thread.concierge").into(), &stamp),
                    content,
                )
                .into_any_element(),
                Actor::Agent(agent) => to_you(
                    AppIcon::Agent,
                    agent_said(&id, shell, &agent, &stamp, cx),
                    content,
                )
                .into_any_element(),
            }
        }
        Block::Proposal {
            id,
            proposal,
            title,
            resolution,
            accepted_as,
        } => {
            let open = shell.store.inbox.iter().find(|d| d.id == proposal).cloned();
            match (resolution, open) {
                (ProposalResolution::Open, Some(decision)) => div()
                    .max_w(px(text_width() + 60.))
                    .rounded(theme::radius_section())
                    .border_1()
                    .border_color(c(theme::BORDER))
                    .child(proposal_view(shell, &decision, cx))
                    .into_any_element(),
                (ProposalResolution::Dismissed, _) => {
                    muted(trf("ui.thread.proposal.dismissed", &[("title", title)]))
                        .into_any_element()
                }
                (ProposalResolution::Accepted, _) => {
                    let text = trf("ui.thread.proposal.accepted", &[("title", title)]);
                    match accepted_as {
                        Some(task) if task != row.task.id => focusable(
                            div()
                                .id(SharedString::from(format!("accepted-{id}")))
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(theme::text_secondary())
                                .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                                .cursor_pointer()
                                .role(Role::Link)
                                .hover(|s| s.underline())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_task(&task, window, cx);
                                })),
                        )
                        .child(icon(AppIcon::Proposal, ICON_SMALL))
                        .child(text)
                        .into_any_element(),
                        _ => muted(text).into_any_element(),
                    }
                }
                (ProposalResolution::Open, None) => {
                    muted(trf("ui.thread.proposal.open", &[("title", title)])).into_any_element()
                }
            }
        }
    }
}

/// What one agent waits for, as in the conversation of the task.
pub fn asks_of(
    shell: &mut Shell,
    row: &Row,
    agent: &AgentRef,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let blocks = model::blocks(&shell.thread.thread, &shell.thread.runs, Timestamp::now());
    blocks
        .into_iter()
        .filter(|b| matches!(b, Block::Ask { from: Some(from), .. } if from == agent))
        .map(|b| in_talk(block_view(shell, row, b, window, cx)).into_any_element())
        .collect()
}

#[allow(clippy::too_many_arguments)] // one bubble, one call
fn human(
    shell: &Shell,
    id: &str,
    text: String,
    stamp: &str,
    files: &[Attachment],
    execution: Option<ExecutionId>,
    to: Option<AgentRef>,
    waiting: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let who = match &to {
        Some(agent) if shell.thread.agent_count() > 1 => trf(
            "ui.thread.you_to",
            &[("agent", model::agent_title(&shell.thread.runs, agent))],
        ),
        _ => tr("ui.thread.you"),
    };
    let mut column = from_you(said(who.into(), stamp));
    if !text.is_empty() {
        column = column
            .child(fitted(bubble(true).child(selectable(format!("say-{id}"), text))).justify_end());
    }
    if !files.is_empty() {
        let mut row = div().flex().flex_wrap().justify_end().gap_2();
        for file in files {
            row = row.child(match &execution {
                Some(execution) if file.media_type.starts_with("image/") => {
                    conversation::stored_image(
                        SharedString::from(format!("file-{id}-{}", file.id)),
                        &AttachmentSource::Execution(execution.clone()),
                        &ImageRef {
                            file: file.file.clone(),
                            media_type: file.media_type.clone(),
                        },
                        conversation::SENT,
                        &shell.open_side().thumbs,
                        cx,
                    )
                }
                _ => div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(theme::radius_small())
                    .border_1()
                    .border_color(c(theme::BORDER))
                    .child(icon(AppIcon::Attach, ICON_SMALL))
                    .child(
                        div()
                            .font_family(theme::mono())
                            .text_size(theme::text_meta())
                            .child(file.file.clone()),
                    )
                    .into_any_element(),
            });
        }
        column = column.child(row);
    }
    column.children(waiting.then(|| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(tr("ui.chats.waiting"))
    }))
}

/// A message that has just left: as it will be, with its state where the time will be.
pub(super) fn going(message: &Going, cx: &mut Context<Shell>) -> Div {
    let mut column = from_you(
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(tr("ui.thread.you_sending")),
    );
    if !message.text.is_empty() {
        let id = format!("say-{}", message.id);
        let words = selectable(id, message.text.clone());
        column = column.child(fitted(bubble(true).child(words)).justify_end());
    }
    column.children(message.images(cx))
}

/// A document in the conversation: a click opens it.
fn document_card(
    id: &str,
    name: String,
    title: String,
    line: String,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    focusable(
        div()
            .id(SharedString::from(format!("doc-{id}")))
            .flex()
            .items_center()
            .gap(px(14.))
            .max_w(px(text_width()))
            .min_w_0()
            .px_4()
            .py_3()
            .rounded(theme::radius())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(move |this, _, _, cx| {
                open_tab(this, Tab::Document(name.clone()), cx);
            })),
    )
    .child(div().flex_none().child(icon(AppIcon::FileRead, ICON)))
    .child(
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .children((!line.is_empty()).then(|| muted(line).line_clamp(2).text_ellipsis())),
    )
    .child(div().flex_none().child(icon(AppIcon::ChevronRight, ICON)))
}

/// What is asked in the conversation. `on_lines`: the page has the room for one line each.
pub(super) fn ask_view(
    shell: &mut Shell,
    row: &Row,
    ask: Block,
    layout: Layout,
    alerts: &[Decision],
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Block::Ask {
        id,
        request,
        prompt,
        options,
        from,
        held: concierge,
        ..
    } = ask
    else {
        return div().into_any_element();
    };
    let held = model::holds_ask(&row.task, &request, &shell.store.inbox);
    let known = shell.store.inbox.iter().find(|d| d.id == request).cloned();
    match known {
        // A gate, a permission, a failure: the full card with its choices.
        Some(decision)
            if concierge.is_none() && !matches!(decision.body, DecisionBody::Question { .. }) =>
        {
            decision_view(shell, &decision, held, layout.close, alerts, window, cx)
        }
        _ => {
            let ask = Ask {
                id,
                request,
                prompt,
                options,
                from,
                concierge,
                held,
            };
            question(shell, ask, layout, alerts, cx).into_any_element()
        }
    }
}
