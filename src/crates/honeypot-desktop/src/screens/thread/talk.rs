//! The conversation of a task: what the human, the concierge and the agents said, the documents,
//! the questions with their answers.

use gpui_kit::component::text::TextView;
use gpui_kit::*;
use honeypot_core::event::Attachment;
use honeypot_core::projection::ProposalResolution;
use honeypot_core::{Actor, AgentRef, ExecutionId, RequestId};
use jiff::Timestamp;

use super::{Panel, SIDE, agent_chip, follow, older, open_panel, task_header};
use crate::app::Shell;
use crate::board::Row;
use crate::client::{Answer, AttachmentSource, Decision, DecisionBody};
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::board::proposal_view;
use crate::screens::conversation::{self, Composer};
use crate::screens::inbox::{self, CardOptions};
use crate::screens::lifecycle;
use crate::theme::{self, c};
use crate::thread::{self as model, Block};
use crate::viewmodel::{Choice, ImageRef};

/// Widest line of text.
const TEXT_WIDTH: f32 = 660.;

fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.thread.message
}

/// Writes to the task; HoneyPot chooses who reads it.
pub fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.cockpit.selected.clone() else {
        return;
    };
    let Some(message) = shell.thread.message.message(cx) else {
        return;
    };
    if !shell.thread.thread.can_write() {
        return;
    }
    shell.thread.scroll.scroll_to_bottom();
    shell.call(
        window,
        cx,
        move |client| client.write_to_task(&task, message, None),
        |shell, _, window, cx| shell.thread.message.clear(window, cx),
    );
}

pub fn render(
    shell: &mut Shell,
    row: &Row,
    agents_hidden: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let now = Timestamp::now();
    let blocks = if shell.thread.ready {
        model::blocks(
            &shell.thread.thread,
            &shell.thread.runs,
            &row.task.description,
            now,
        )
    } else {
        Vec::new()
    };
    // What waits for the human without a place in the thread: a stuck task.
    let elsewhere: Vec<Decision> = shell
        .store
        .inbox
        .iter()
        .filter(|d| d.task == row.task.id)
        .filter(|d| {
            !blocks.iter().any(|b| match b {
                Block::Ask { request, .. } => *request == d.id,
                Block::Proposal { proposal, .. } => *proposal == d.id,
                _ => false,
            })
        })
        .cloned()
        .collect();
    let (skip, more) = older(shell, blocks.len(), cx);
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .gap(px(22.))
        .px(px(SIDE))
        .py_6()
        .children(more);
    if !shell.thread.ready {
        column = column.child(muted(tr("ui.project.loading")));
    }
    for block in blocks.into_iter().skip(skip) {
        column = column.child(block_view(shell, row, block, window, cx));
    }
    for decision in &elsewhere {
        column = column.child(decision_view(shell, decision, window, cx));
    }
    follow(&shell.thread.scroll);
    let reason = shell
        .cockpit
        .exec
        .clone()
        .and_then(|exec| lifecycle::reason_panel(shell, &exec, cx))
        .map(|panel| panel.mx(px(SIDE)));
    let write: AnyElement = if shell.thread.thread.can_write() {
        div()
            .flex_none()
            .px(px(SIDE))
            .pt_2()
            .pb_5()
            .child(conversation::write_box(
                &shell.thread.message,
                "thread-message",
                composer,
                send,
                cx,
            ))
            .into_any_element()
    } else if shell.thread.ready {
        div()
            .flex_none()
            .px(px(SIDE))
            .py_4()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(muted(tr("ui.thread.nobody")))
            .into_any_element()
    } else {
        div().into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(task_header(shell, row, agents_hidden, cx))
        .children(lifecycle::error_line(shell, cx))
        .children(reason)
        .child(
            div()
                .id("thread-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.thread.scroll)
                .child(column),
        )
        .child(write)
        .into_any_element()
}

/// "The task, 9:14", then what was said.
fn said(who: String, stamp: &str) -> Div {
    div()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(format!("{who}, {stamp}"))
}

fn text_of(id: &str, text: String) -> Div {
    div().max_w(px(TEXT_WIDTH)).min_w_0().child(
        TextView::markdown(SharedString::from(format!("say-{id}")), text)
            .selectable(true)
            .text_size(px(15.)),
    )
}

fn stack() -> Div {
    div().flex().flex_col().items_start().min_w_0().gap_1p5()
}

fn block_view(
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
            .gap_2()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(if alert {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            }))
            .children(alert.then(|| icon(AppIcon::CircleAlert, ICON_SMALL)))
            .child(div().min_w_0().child(text))
            .into_any_element(),
        Block::Start { text, stamp, .. } => stack()
            .child(said(tr("ui.thread.tab.description").into(), &stamp))
            .child(
                focusable(
                    div()
                        .id("thread-start")
                        .max_w(px(TEXT_WIDTH))
                        .px_4()
                        .py_3()
                        .rounded(theme::radius())
                        .bg(c(theme::SURFACE_MUTED))
                        .text_size(px(15.))
                        .cursor_pointer()
                        .role(Role::Button)
                        .aria_label(tr("ui.thread.tab.description"))
                        .on_click(
                            cx.listener(|this, _, _, cx| open_panel(this, Panel::Description, cx)),
                        ),
                )
                .child(div().line_clamp(6).text_ellipsis().child(text)),
            )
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
        Block::Concierge { id, text, stamp } => stack()
            .child(said(tr("ui.thread.concierge").into(), &stamp))
            .child(text_of(&id, text))
            .into_any_element(),
        Block::Agent {
            id,
            from,
            text,
            stamp,
        } => stack()
            .child(said(tr("ui.thread.task").into(), &stamp))
            .child(text_of(&id, text))
            .child(agent_chip(
                SharedString::from(format!("from-{id}")),
                shell,
                &from,
                cx,
            ))
            .into_any_element(),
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
            let author = match &by {
                Actor::Agent(agent) => Some(agent_chip(
                    SharedString::from(format!("from-{id}")),
                    shell,
                    agent,
                    cx,
                )),
                _ => None,
            };
            stack()
                .child(said(tr("ui.thread.task").into(), &stamp))
                .child(document_card(&id, name, title, line, cx))
                .children(author)
                .into_any_element()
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
            let who = match by {
                Actor::Concierge => tr("ui.thread.concierge").to_string(),
                Actor::Agent(agent) => model::agent_title(&shell.thread.runs, &agent),
                Actor::Human => tr("ui.thread.you").to_string(),
            };
            stack()
                .id(SharedString::from(format!("answered-{id}")))
                .max_w(px(TEXT_WIDTH))
                .px_4()
                .py_3()
                .rounded(theme::radius())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(muted(prompt))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .child(div().flex_none().mt(px(2.)).child(icon_colored(
                            AppIcon::Check,
                            ICON,
                            theme::SUCCESS,
                        )))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(15.))
                                .font_weight(FontWeight::MEDIUM)
                                .child(answer),
                        ),
                )
                .child(said(who, &stamp))
                .children(source.filter(|s| !s.is_empty()).map(|quote| {
                    div()
                        .pl_3()
                        .border_l_2()
                        .border_color(c(theme::BORDER_STRONG))
                        .text_size(px(theme::TEXT_SECONDARY))
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .line_clamp(3)
                        .text_ellipsis()
                        .child(quote)
                }))
                .into_any_element()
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
                    .max_w(px(TEXT_WIDTH + 60.))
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
                                .text_size(px(theme::TEXT_SECONDARY))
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
    let blocks = model::blocks(
        &shell.thread.thread,
        &shell.thread.runs,
        "",
        Timestamp::now(),
    );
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
    let mut column = div()
        .flex()
        .flex_col()
        .items_end()
        .gap_1p5()
        .child(said(who.into(), stamp));
    if !text.is_empty() {
        column = column.child(
            div()
                .max_w(px(TEXT_WIDTH - 60.))
                .px_4()
                .py(px(10.))
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_MUTED))
                .text_size(px(15.))
                .child(text),
        );
    }
    if !files.is_empty() {
        let mut row = div().flex().flex_wrap().justify_end().gap_2();
        for file in files {
            row = row.child(match &execution {
                Some(execution) if file.media_type.starts_with("image/") => {
                    conversation::sent_image(
                        SharedString::from(format!("file-{id}-{}", file.id)),
                        &AttachmentSource::Execution(execution.clone()),
                        &ImageRef {
                            file: file.file.clone(),
                            media_type: file.media_type.clone(),
                        },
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
                            .font_family(theme::MONO)
                            .text_size(px(theme::TEXT_META))
                            .child(file.file.clone()),
                    )
                    .into_any_element(),
            });
        }
        column = column.child(row);
    }
    column.children(waiting.then(|| {
        div()
            .text_size(px(theme::TEXT_META))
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
            .max_w(px(TEXT_WIDTH))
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
                open_panel(this, Panel::Document(name.clone()), cx);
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
    let mut buttons = div().flex().flex_wrap().gap_2();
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
                inbox::answer(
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
        .max_w(px(TEXT_WIDTH))
        .p(px(18.))
        .rounded(theme::radius_section())
        .border_1()
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(head),
        )
        .children((!rest.is_empty()).then(|| {
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(TextView::markdown(
                    SharedString::from(format!("ask-{id}")),
                    rest,
                ))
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

/// The card the inbox shows, for everything that is not a plain question.
fn decision_view(
    shell: &mut Shell,
    decision: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if let DecisionBody::DiffReview { summary, .. } = &decision.body {
        let review = decision.clone();
        return stack()
            .gap_3()
            .w_full()
            .max_w(px(TEXT_WIDTH))
            .p(px(18.))
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::ACCENT))
            .bg(c(theme::YOUR_TURN_BG))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.board.say.review")),
            )
            .children((!summary.trim().is_empty()).then(|| div().child(summary.clone())))
            .child(
                tall(button(
                    SharedString::from(format!("review-{}", decision.id)),
                    tr("ui.board.act.review"),
                    BtnKind::Primary,
                ))
                .on_click(cx.listener(move |this, _, window, cx| {
                    inbox::run_choice(this, &review, Choice::OpenReview, window, cx);
                })),
            )
            .into_any_element();
    }
    let options = CardOptions {
        selected: false,
        links: false,
    };
    div()
        .max_w(px(TEXT_WIDTH + 60.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::ACCENT))
        .child(inbox::decision_card(shell, decision, options, window, cx))
        .into_any_element()
}
