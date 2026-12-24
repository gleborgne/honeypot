//! The conversation of a task, as in a messenger: what the concierge and the agents said in
//! bubbles at left, the human at right; the documents, the questions with their answers.

use gpui_kit::*;
use honeypot_core::event::Attachment;
use honeypot_core::projection::ProposalResolution;
use honeypot_core::{Actor, AgentRef, ExecutionId, RequestId, TaskUpdateKind};
use jiff::Timestamp;

use super::{agent_chip, open_tab, page_parts::column};
use crate::app::Shell;
use crate::screens::board::proposal_view;
use crate::screens::conversation;
use crate::screens::decisions;
use honeypot_client::{Answer, AttachmentSource, Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Block};
use honeypot_view::viewmodel::{ImageRef, decision_choices, quick_review_of};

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

fn text_of(id: &str, text: String) -> Div {
    bubble(false).child(
        markdown(SharedString::from(format!("say-{id}")), text)
            .selectable(true)
            .text_size(theme::text_lead()),
    )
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
        } => human(shell, &id, text, &stamp, &files, execution, to, waiting, cx).into_any_element(),
        Block::Concierge { id, text, stamp } => to_you(
            AppIcon::Concierge,
            said(tr("ui.thread.concierge").into(), &stamp),
            text_of(&id, text),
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
            text_of(&id, text),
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
                stack().child(head).child(text_of(&id, text)),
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
        Block::Ask {
            id,
            request,
            prompt,
            options,
            from,
            held,
        } => {
            let decision = shell.store.inbox.iter().find(|d| d.id == request).cloned();
            match decision {
                // A gate, a permission, a failure: the full card with its choices.
                Some(decision)
                    if held.is_none()
                        && !matches!(decision.body, DecisionBody::Question { .. }) =>
                {
                    decision_view(shell, &decision, window, cx)
                }
                _ => question(shell, &id, request, prompt, &options, from, held, cx)
                    .into_any_element(),
            }
        }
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
                    .child(proposal_view(&decision, cx))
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
        .map(|b| block_view(shell, row, b, window, cx))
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
                        &shell.store.thumbs,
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

/// A question: yellow while it waits for the human, plain while the concierge looks for the
/// answer. Without options the message box answers it.
#[allow(clippy::too_many_arguments)] // one card, one call
fn question(
    shell: &Shell,
    id: &str,
    request: RequestId,
    prompt: String,
    options: &[String],
    from: Option<AgentRef>,
    held: Option<String>,
    cx: &mut Context<Shell>,
) -> Div {
    // The first line is the question, the rest explains it.
    let (head, rest) = match prompt.split_once('\n') {
        Some((head, rest)) => (head.trim().to_owned(), rest.trim().to_owned()),
        None => (prompt, String::new()),
    };
    let mut buttons = div().flex().flex_wrap().w_full().gap_2();
    for (ix, option) in options.iter().enumerate() {
        let (request, reply) = (request.clone(), option.clone());
        let kind = if ix == 0 && held.is_none() {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        };
        buttons = buttons.child(
            tall(button(
                SharedString::from(format!("option-{id}-{ix}")),
                option.clone(),
                kind,
            ))
            .h_auto()
            .min_h(px(TALL))
            .py_2()
            .flex_shrink_1()
            .whitespace_normal()
            .on_click(cx.listener(move |this, _, window, cx| {
                decisions::answer(
                    this,
                    &request,
                    Answer::Reply(reply.clone()),
                    None,
                    window,
                    cx,
                );
            })),
        );
    }
    let card = stack()
        .gap_3()
        .w_full()
        .max_w(px(column()))
        .p(px(18.))
        .rounded(theme::radius_section())
        .border_1()
        .child(
            selectable(format!("ask-head-{id}"), head)
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD),
        )
        .children((!rest.is_empty()).then(|| {
            div()
                .w_full()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(markdown(SharedString::from(format!("ask-{id}")), rest).selectable(true))
        }))
        .children(from.map(|agent| {
            agent_chip(
                SharedString::from(format!("ask-from-{id}")),
                shell,
                &agent,
                cx,
            )
        }))
        .children((!options.is_empty()).then_some(buttons))
        .children(
            (options.is_empty() && held.is_none()).then(|| muted(tr("ui.thread.answer_below"))),
        );
    match held {
        None => card
            .bg(c(theme::YOUR_TURN_BG))
            .border_color(c(theme::ACCENT)),
        Some(until) => card
            .bg(c(theme::SURFACE_SOFT))
            .border_color(c(theme::BORDER))
            .child(muted(trf("ui.thread.held", &[("time", until)]))),
    }
}

/// The decision card, for everything that is not a plain question.
pub(super) fn decision_view(
    shell: &mut Shell,
    decision: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if let DecisionBody::DiffReview { summary, .. } = &decision.body {
        let rule = quick_review_of(&decision.body);
        let title = if rule.is_some_and(|rule| rule.is_blocked()) {
            tr("ui.review.override.title")
        } else {
            tr("ui.board.say.review")
        };
        let mut row = div().flex().flex_wrap().w_full().gap_2();
        for (ix, choice) in decision_choices(&decision.body).into_iter().enumerate() {
            let kind = if ix == 0 {
                BtnKind::Primary
            } else {
                BtnKind::Secondary
            };
            let target = decision.clone();
            row = row.child(
                with_tooltip(
                    tall(button(
                        SharedString::from(format!("review-{ix}-{}", decision.id)),
                        decisions::review_label(decision, choice),
                        kind,
                    )),
                    decisions::review_tip(decision, choice),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    decisions::run_choice(this, &target, choice, window, cx);
                })),
            );
        }
        return stack()
            .gap_3()
            .w_full()
            .max_w(px(column()))
            .p(px(18.))
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::ACCENT))
            .bg(c(theme::YOUR_TURN_BG))
            .child(
                div()
                    .text_size(theme::text_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(decisions::review_notice(decision).map(|notice| notice.w_full()))
            .children(
                (!summary.trim().is_empty()).then(|| {
                    selectable(format!("review-summary-{}", decision.id), summary.clone())
                }),
            )
            .child(row)
            .into_any_element();
    }
    div()
        .w_full()
        .max_w(px(column()))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::ACCENT))
        .child(decisions::decision_card(shell, decision, window, cx))
        .into_any_element()
}
