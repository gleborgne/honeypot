//! The work of one agent, in place of the conversation of its task: what it was asked, what it
//! says, the tools it uses (folded), and a box to write to it.

use gpui_kit::component::text::TextView;
use gpui_kit::*;
use honeypot_core::{AgentRef, PlanStatus};
use jiff::Timestamp;

use super::{INDENT, Panel, SIDE, breadcrumb, follow, older, segment_line, talk};
use crate::app::Shell;
use crate::screens::board::mono_label;
use crate::screens::conversation::{self, Composer};
use honeypot_client::AttachmentSource;
use honeypot_client::board::TaskAgent;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::thread::{self as model, AgentState, Work};
use honeypot_view::viewmodel;

fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.thread.agent_message
}

/// Writes to the open agent; the message shows in the thread of the task too.
pub fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(task), Panel::Agent(agent)) =
        (shell.cockpit.selected.clone(), shell.thread.panel.clone())
    else {
        return;
    };
    let Some(message) = shell.thread.agent_message.message(cx) else {
        return;
    };
    shell.thread.scroll.scroll_to_bottom();
    shell.call(
        window,
        cx,
        move |client| client.write_to_task(&task, message, Some(agent)),
        |shell, _, window, cx| shell.thread.agent_message.clear(window, cx),
    );
}

pub fn render(
    shell: &mut Shell,
    row: &Row,
    id: &AgentRef,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let now = Timestamp::now();
    let agent = model::find_agent(&shell.thread.runs, id).cloned();
    let state = model::agent_groups(&shell.thread.runs, &shell.thread.thread, now)
        .into_iter()
        .flat_map(|g| g.rows)
        .find(|r| r.agent == *id)
        .map(|r| r.state);
    let work = shell
        .thread
        .transcript
        .as_ref()
        .map(|t| model::work(&t.entries, now));
    let head = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .pt(px(14.))
        .pb_4()
        .pl_6()
        .pr(px(SIDE))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(breadcrumb(
            row,
            Panel::Talk,
            model::agent_title(&shell.thread.runs, id),
            cx,
        ))
        .children(agent.as_ref().map(|agent| identity(agent, state)))
        .children(
            agent
                .as_ref()
                .and_then(|agent| steps(shell, agent, state, cx)),
        );

    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .gap(px(18.))
        .pl(px(INDENT))
        .pr(px(SIDE))
        .py_6();
    match work {
        None => column = column.child(muted(tr("ui.project.loading"))),
        Some(work) => {
            let empty = work.is_empty();
            let (skip, more) = older(shell, work.len(), cx);
            column = column.children(more);
            for block in work.into_iter().skip(skip) {
                column = column.children(work_view(shell, id, block, cx));
            }
            if empty {
                column = column.child(muted(tr("ui.thread.agent.nothing_yet")));
            }
        }
    }
    // What this agent waits for, at the end of its work.
    column = column.children(talk::asks_of(shell, row, id, window, cx));
    if state == Some(AgentState::Working) {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_color(c(theme::RUNNING))
                .child(spinner("agent-working"))
                .child(muted(tr("ui.chats.working"))),
        );
    }
    follow(&shell.thread.scroll);

    let live = agent.as_ref().is_some_and(|a| a.status.is_live());
    let foot = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .pl(px(INDENT))
        .pr(px(SIDE))
        .pt_2()
        .pb_4();
    let foot = if live {
        foot.child(conversation::write_box(
            &shell.thread.agent_message,
            "agent-message",
            composer,
            send,
            cx,
        ))
        .child(muted(tr("ui.thread.agent.also_in_task")))
    } else {
        foot.children(
            agent
                .is_some()
                .then(|| muted(tr("ui.thread.agent.finished"))),
        )
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .child(head)
        .child(
            div()
                .id("agent-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&shell.thread.scroll)
                .child(column),
        )
        .child(foot)
        .into_any_element()
}

/// "Claude Opus, waits for your answer", then its worktree.
fn identity(agent: &TaskAgent, state: Option<AgentState>) -> Div {
    let (color, key) = match state {
        Some(AgentState::Asks) => (theme::ACCENT, "ui.thread.agent.asks"),
        Some(AgentState::Working) => (theme::RUNNING, "ui.thread.agent.working"),
        Some(AgentState::Asleep) => (theme::RUNNING, "ui.thread.agent.asleep"),
        Some(AgentState::Failed) => (theme::DANGER, "ui.thread.agent.failed"),
        Some(AgentState::Done) => (theme::SUCCESS, "ui.thread.agent.done"),
        Some(AgentState::Queued) | None => (theme::TEXT_SUBTLE, "ui.thread.agent.queued"),
    };
    let who = agent
        .harness
        .as_deref()
        .map(model::harness_title)
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| agent.name.clone());
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .pl(px(INDENT - 24.))
        .child(status_dot(Some(color)))
        .child(muted(format!("{who}, {}", tr(key))))
        .children(agent.worktree.clone().map(mono_label))
}

/// "Step 3 of 5", the pieces, what it does now; the whole list under it on demand.
fn steps(
    shell: &Shell,
    agent: &TaskAgent,
    state: Option<AgentState>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let progress = agent.progress.as_ref()?;
    let title = match progress.total {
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
    let segments = model::step_segments(progress, state == Some(AgentState::Asks));
    let open = shell.thread.show_steps;
    let has_list = !progress.steps.is_empty();
    let line = div()
        .id("agent-steps")
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children((!segments.is_empty()).then(|| segment_line(&segments, 26., false)))
        .children(
            progress
                .step
                .clone()
                .map(|step| div().min_w_0().truncate().child(step)),
        );
    let line = if has_list {
        focusable(line)
            .cursor_pointer()
            .role(Role::Button)
            .aria_expanded(open)
            .on_click(cx.listener(|this, _, _, cx| {
                this.thread.show_steps = !this.thread.show_steps;
                cx.notify();
            }))
            .child(icon(
                if open {
                    AppIcon::ChevronUp
                } else {
                    AppIcon::ChevronDown
                },
                ICON_SMALL,
            ))
    } else {
        line
    };
    let mut block = div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_2()
        .pl(px(INDENT - 24.))
        .child(line);
    if open && has_list {
        for step in &progress.steps {
            let (name, color) = match step.status {
                PlanStatus::Completed => (AppIcon::CircleCheck, theme::SUCCESS),
                PlanStatus::InProgress => (AppIcon::Doing, theme::RUNNING),
                PlanStatus::Pending => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
            };
            block = block.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon_colored(name, ICON, color))
                    .child(div().min_w_0().child(step.title.clone())),
            );
        }
    }
    Some(block)
}

/// Longest instruction shown whole, in characters.
const LONG_ORDER: usize = 700;

fn work_view(
    shell: &Shell,
    agent: &AgentRef,
    block: Work,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let stamp_line = |stamp: String| {
        div()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(stamp)
    };
    let markdown = |seq: u64, text: String| {
        TextView::markdown(SharedString::from(format!("work-{seq}")), text).selectable(true)
    };
    Some(match block {
        Work::Order {
            seq,
            text,
            stamp,
            first,
        } => {
            let key = if first {
                "ui.thread.agent.order"
            } else {
                "ui.thread.agent.order_more"
            };
            let long = text.chars().count() > LONG_ORDER;
            let open = !long || shell.thread.opened.contains(&seq);
            let body = div().min_w_0().child(markdown(seq, text));
            let body = if open {
                body
            } else {
                body.max_h(px(160.)).overflow_hidden()
            };
            div()
                .flex()
                .flex_col()
                .gap_1()
                .px(px(14.))
                .py_3()
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_MUTED))
                .child(stamp_line(trf(key, &[("time", stamp)]).into()))
                .child(body)
                .children(long.then(|| {
                    div().flex().child(
                        button(
                            SharedString::from(format!("order-{seq}")),
                            tr(if open {
                                "ui.thread.show_less"
                            } else {
                                "ui.thread.show_more"
                            }),
                            BtnKind::Ghost,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| toggle(this, seq, cx))),
                    )
                }))
                .into_any_element()
        }
        Work::Said { seq, text, stamp } => div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_0p5()
            .child(stamp_line(stamp))
            .child(markdown(seq, text))
            .into_any_element(),
        Work::Human {
            seq,
            text,
            images,
            stamp,
            waiting,
            concierge,
        } => {
            let who = tr(if concierge {
                "ui.thread.concierge"
            } else {
                "ui.thread.you"
            });
            let source = AttachmentSource::Execution(agent.execution.clone());
            let mut pictures = div().flex().flex_wrap().justify_end().gap_2();
            for (ix, image) in images.iter().enumerate() {
                pictures = pictures.child(conversation::sent_image(
                    SharedString::from(format!("work-image-{seq}-{ix}")),
                    &source,
                    image,
                    &shell.store.thumbs,
                    cx,
                ));
            }
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1p5()
                .child(stamp_line(format!("{who}, {stamp}")))
                .children((!text.is_empty()).then(|| {
                    div()
                        .max_w(px(560.))
                        .px_4()
                        .py(px(10.))
                        .rounded(theme::radius())
                        .bg(c(theme::SURFACE_MUTED))
                        .child(text)
                }))
                .children((!images.is_empty()).then_some(pictures))
                .children(waiting.then(|| stamp_line(tr("ui.chats.waiting").into())))
                .into_any_element()
        }
        Work::Tools { seq, title, lines } => {
            let open = shell.thread.opened.contains(&seq);
            let failed = lines.iter().any(|l| l.failed);
            let head = focusable(
                div()
                    .id(SharedString::from(format!("tools-{seq}")))
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(px(TALL))
                    .px_3()
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(title.clone())
                    .aria_expanded(open)
                    .on_click(cx.listener(move |this, _, _, cx| toggle(this, seq, cx))),
            )
            .children(failed.then(|| icon_colored(AppIcon::CircleAlert, ICON_SMALL, theme::DANGER)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(title),
            )
            .child(icon(
                if open {
                    AppIcon::ChevronUp
                } else {
                    AppIcon::ChevronDown
                },
                ICON_SMALL,
            ));
            let mut block = card().overflow_hidden().child(head);
            if open {
                for line in lines {
                    block = block.child(tool_line(line));
                }
            }
            block.into_any_element()
        }
        // Still open: its card is at the end.
        Work::Permission { allowed: None, .. } => return None,
        Work::Permission {
            text,
            allowed: Some(allowed),
            ..
        } => div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(
                AppIcon::Permission,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .child(muted(text).min_w_0().truncate())
            .child(if allowed {
                tag(tr("ui.thread.agent.allowed"), viewmodel::TagKind::Ok)
            } else {
                tag(tr("ui.thread.agent.denied"), viewmodel::TagKind::Bad)
            })
            .into_any_element(),
        Work::Error { text, .. } => div()
            .px_3()
            .py_2()
            .rounded(theme::radius())
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .child(text)
            .into_any_element(),
    })
}

fn toggle(shell: &mut Shell, seq: u64, cx: &mut Context<Shell>) {
    if !shell.thread.opened.remove(&seq) {
        shell.thread.opened.insert(seq);
    }
    cx.notify();
}

/// One tool call: what it did, then what it gave back.
fn tool_line(line: model::ToolLine) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().mt(px(2.)).child(icon_colored(
                    conversation::tool_icon(&line.tool),
                    ICON_SMALL,
                    if line.failed {
                        theme::DANGER
                    } else {
                        theme::TEXT_SUBTLE
                    },
                )))
                .child(
                    div()
                        .min_w_0()
                        .font_family(theme::MONO)
                        .text_size(px(theme::TEXT_META))
                        .child(viewmodel::tool_use_text(&line.tool)),
                ),
        )
        .children(line.output.map(|output| {
            div()
                .p_2()
                .overflow_hidden()
                .rounded(px(6.))
                .bg(c(theme::SURFACE_SOFT))
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_META))
                .text_color(c(if line.failed {
                    theme::DANGER
                } else {
                    theme::TEXT_STRONG_MUTED
                }))
                .child(output)
        }))
}
