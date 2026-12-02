//! Task cockpit (Main.dc.html): task list, step timeline, agent lanes, tabs Log / Diff /
//! Artifacts / Scratchpad, message bar, checkpoints, artifacts and the "next decision" callout.

use std::time::Duration;

use gpui_kit::base::SelectableText;
use gpui_kit::*;
use honeypot_core::{ExecutionId, ExecutionStatus, RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::conversation::{self, Composer};
use crate::screens::launch::LaunchDialog;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, LogRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Log,
    Diff,
    Artifacts,
    Scratchpad,
    /// The conversation of one agent (`CockpitState::chat_agent`).
    Chat,
}

pub struct CockpitState {
    pub selected: Option<TaskId>,
    pub exec: Option<ExecutionView>,
    pub tab: Tab,
    entries: Vec<LogEntry>,
    rows: Vec<LogRow>,
    follow: bool,
    log_scroll: UniformListScrollHandle,
    log_focus: FocusHandle,
    diff_lines: Vec<DiffLine>,
    diff_scroll: UniformListScrollHandle,
    /// Name and text of the artifact being read.
    artifact: Option<(String, String)>,
    scratchpad: String,
    message: Composer,
    /// The agents of the execution that hold (or held) a conversation.
    sessions: Vec<AgentSession>,
    /// Index of the session that receives the message.
    target: usize,
    /// The agent whose conversation the Chat tab shows, and that conversation.
    chat_agent: Option<String>,
    transcript: Option<AgentTranscript>,
    copied: bool,
}

impl CockpitState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let message = Composer::new(
            tr("ui.cockpit.message.placeholder"),
            send_message,
            window,
            cx,
        );
        Self {
            selected: None,
            exec: None,
            tab: Tab::Log,
            entries: vec![],
            rows: vec![],
            follow: true,
            log_scroll: UniformListScrollHandle::new(),
            log_focus: cx.focus_handle(),
            diff_lines: vec![],
            diff_scroll: UniformListScrollHandle::new(),
            artifact: None,
            scratchpad: String::new(),
            message,
            sessions: vec![],
            target: 0,
            chat_agent: None,
            transcript: None,
            copied: false,
        }
    }

    /// Same selection, fresh inputs and translated rows (after a language switch).
    pub fn rebuilt(&self, store: &mut Store, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut fresh = Self::new(window, cx);
        fresh.tab = self.tab;
        if let Some(task) = self.selected.clone() {
            fresh.select(&task, store, window, cx);
        }
        fresh.target = self.target;
        fresh.chat_agent = self.chat_agent.clone();
        fresh.reload(store);
        fresh
    }

    pub fn select(
        &mut self,
        task: &TaskId,
        store: &mut Store,
        _window: &mut Window,
        _cx: &mut Context<Shell>,
    ) {
        if self.selected.as_ref() != Some(task) {
            self.target = 0;
            self.chat_agent = None;
            if self.tab == Tab::Chat {
                self.tab = Tab::Log;
            }
        }
        self.selected = Some(task.clone());
        self.artifact = None;
        self.follow = true;
        self.reload(store);
    }

    /// Reloads the execution of the selected task and its heavy parts (log, diff, scratchpad).
    pub fn reload(&mut self, store: &mut Store) {
        let Some(task) = self.selected.clone() else {
            return;
        };
        let exec = store.client.execution(&task);
        self.exec = store.keep(exec).flatten();
        self.entries.clear();
        self.rows.clear();
        self.diff_lines.clear();
        self.scratchpad.clear();
        let Some(id) = self.exec.as_ref().map(|e| e.id.clone()) else {
            return;
        };
        let log = store.client.log(&id);
        self.entries = store.keep(log).unwrap_or_default();
        self.rows = self.entries.iter().map(viewmodel::log_row).collect();
        let diff = store.client.diff(&id);
        self.diff_lines = store
            .keep(diff)
            .map(|d| viewmodel::flatten_diff(&d))
            .unwrap_or_default();
        let pad = store.client.scratchpad(&id);
        self.scratchpad = store.keep(pad).unwrap_or_default();
        let sessions = store.client.sessions(&id);
        if let Some(sessions) = store.keep(sessions) {
            self.sessions = sessions;
        }
        self.transcript = match &self.chat_agent {
            Some(agent) => {
                let transcript = store.client.transcript(&id, agent);
                // While the cache loads, keep the conversation on screen.
                store
                    .keep(transcript)
                    .or_else(|| self.transcript.take().filter(|t| &t.agent == agent))
            }
            None => None,
        };
    }

    /// The session that receives the message.
    fn target_session(&self) -> Option<&AgentSession> {
        self.sessions
            .get(self.target)
            .or_else(|| self.sessions.first())
    }

    /// Shows the conversation of `agent` in the Chat tab; messages go to it.
    fn open_chat(&mut self, agent: &str, store: &mut Store) {
        if let Some(n) = self.sessions.iter().position(|s| s.agent == agent) {
            self.target = n;
        }
        self.chat_agent = Some(agent.to_owned());
        self.tab = Tab::Chat;
        self.reload(store);
    }

    /// A live journal line. Returns `true` if it belongs to the open execution.
    pub fn push_log(&mut self, execution: &ExecutionId, entry: LogEntry) -> bool {
        if self.exec.as_ref().map(|e| &e.id) != Some(execution) {
            return false;
        }
        self.rows.push(viewmodel::log_row(&entry));
        self.entries.push(entry);
        true
    }
}

fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.cockpit.message
}

fn send_message(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let state = &shell.cockpit;
    let Some(exec) = state.exec.as_ref() else {
        return;
    };
    let Some(session) = state.target_session() else {
        return;
    };
    let Some(message) = state.message.message(cx) else {
        return;
    };
    let (id, agent) = (exec.id.clone(), session.agent.clone());
    shell.call(
        window,
        cx,
        move |client| client.send_message(&id, &agent, message),
        |shell, _, window, cx| shell.cockpit.message.clear(window, cx),
    );
}

/// Answers a permission asked in an agent's conversation (the same request as in the inbox).
fn answer_permission(
    shell: &mut Shell,
    request: RequestId,
    allow: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let answer = if allow {
        Answer::Allow(PermissionScope::Once)
    } else {
        Answer::Deny
    };
    shell.call(
        window,
        cx,
        move |client| {
            client.answer(
                &request,
                AnswerRequest {
                    answer,
                    comment: None,
                },
            )
        },
        |_, _, _, _| {},
    );
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    div()
        .size_full()
        .flex()
        .child(task_list(shell, cx))
        .child(main_area(shell, window, cx))
        .into_any_element()
}

// ---------------------------------------------------------------- left column

fn task_list(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let project = shell.project.as_ref().map(|p| p.as_str().to_owned());
    let groups = viewmodel::group_tasks(&shell.store.tasks, project.as_deref());
    let selected = shell.cockpit.selected.clone();
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .overflow_y_scroll()
        .size_full();
    for (group, cards) in groups {
        list = list.child(div().mt_2().child(section_label(format!(
            "{} · {}",
            tr(group.title_key()),
            cards.len()
        ))));
        for card in cards {
            let id = card.id.clone();
            let is_selected = selected.as_ref() == Some(&card.id);
            let mut row = div()
                .id(format!("task-{}", card.id))
                .flex()
                .gap_2()
                .px_2()
                .py(px(7.))
                .rounded(theme::radius_small())
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx)))
                .child(
                    div()
                        .mt(px(5.))
                        .child(status_dot(viewmodel::task_dot(&card))),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(card.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(format!(
                                    "{} · {}",
                                    card.project,
                                    viewmodel::task_meta(&card)
                                )),
                        ),
                );
            if is_selected {
                row = row
                    .bg(c(theme::SURFACE))
                    .border_1()
                    .border_color(c(theme::BORDER));
            }
            list = list.child(row);
        }
    }
    list = list.child(super::close_task::closed_section(shell, cx));
    div()
        .flex_none()
        .w(px(290.))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(list)
}

// ---------------------------------------------------------------- main area

fn main_area(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let Some(task_id) = shell.cockpit.selected.clone() else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state(tr("ui.cockpit.no_task")))
            .into_any_element();
    };
    let Some(card) = shell.store.task(&task_id).cloned() else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state(tr("ui.cockpit.no_task")))
            .into_any_element();
    };
    let Some(exec) = shell.cockpit.exec.clone() else {
        // Never started: offer the launch.
        let launch_task = card.id.clone();
        let edit_task = card.id.clone();
        return div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(card.title.clone()),
            )
            .child(muted(tr("ui.cockpit.not_started")))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("edit-todo", tr("ui.cockpit.edit"), BtnKind::Secondary).on_click(
                            cx.listener(move |this, _, window, cx| {
                                crate::screens::new_task::open_edit(this, &edit_task, window, cx)
                            }),
                        ),
                    )
                    .child(
                        button("launch-todo", tr("ui.cockpit.launch"), BtnKind::Primary).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.launch =
                                    Some(LaunchDialog::for_task(&launch_task, &this.store));
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .into_any_element();
    };

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .flex()
        .flex_col()
        .child(header(shell, &card, &exec, cx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(lanes_and_steps(&exec))
                        .child(tabs_panel(shell, &exec, window, cx)),
                )
                .child(side_panel(shell, &exec, cx)),
        )
        .into_any_element()
}

fn header(
    shell: &Shell,
    card: &TaskCard,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let (bg, fg, dot) = viewmodel::status_colors(exec.status);
    let id = exec.id.clone();
    let id2 = exec.id.clone();
    let task = card.id.clone();
    let mode = match exec.mode {
        WorkMode::Worktree => tr("ui.mode.worktree"),
        WorkMode::CurrentBranch => tr("ui.mode.current_branch"),
    };
    let branch = exec
        .branch
        .clone()
        .map(|b| format!(" · {b}"))
        .unwrap_or_default();
    let _ = shell;
    let mut actions = div()
        .flex()
        .items_center()
        .gap_2()
        .children(super::close_task::close_button(card, exec.status, cx));
    if exec.status == ExecutionStatus::WaitingReview {
        actions = actions.child(
            button(
                "open-review",
                tr("ui.cockpit.open_review"),
                BtnKind::Primary,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.go(Route::Review(task.clone()), window, cx)
            })),
        );
    }
    if exec.status == ExecutionStatus::Paused {
        let id = exec.id.clone();
        actions = actions.child(
            button("resume", tr("ui.cockpit.resume"), BtnKind::Primary).on_click(cx.listener(
                move |this, _, window, cx| {
                    let id = id.clone();
                    this.call(
                        window,
                        cx,
                        move |client| client.control(&id, ControlAction::Resume),
                        |_, _, _, _| {},
                    );
                },
            )),
        );
    }
    if matches!(
        exec.status,
        ExecutionStatus::Running
            | ExecutionStatus::WaitingAnswer
            | ExecutionStatus::WaitingReview
            | ExecutionStatus::Paused
    ) {
        let pausable = exec.status != ExecutionStatus::Paused;
        if pausable {
            let id = id.clone();
            actions = actions.child(
                button("pause", tr("ui.cockpit.pause"), BtnKind::Secondary).on_click(cx.listener(
                    move |this, _, window, cx| {
                        let id = id.clone();
                        this.call(
                            window,
                            cx,
                            move |client| client.control(&id, ControlAction::Pause),
                            |_, _, _, _| {},
                        );
                    },
                )),
            );
        }
        actions = actions.child(
            button("cancel-step", tr("ui.cockpit.cancel_step"), BtnKind::Danger).on_click(
                cx.listener(move |this, _, window, cx| {
                    let id = id2.clone();
                    this.call(
                        window,
                        cx,
                        move |client| client.control(&id, ControlAction::CancelStep),
                        |_, _, _, _| {},
                    );
                }),
            ),
        );
    }
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(card.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(format!(
                            "{} · {} · {}{} · {}",
                            card.project,
                            exec.orchestration,
                            mode,
                            branch,
                            viewmodel::format_age(exec.minutes)
                        )),
                ),
        )
        .child(chip(
            tr(viewmodel::status_label_key(exec.status)),
            bg,
            fg,
            Some(dot),
        ))
        .child(actions)
}

fn lanes_and_steps(exec: &ExecutionView) -> impl IntoElement {
    // Step timeline.
    let mut steps = div().flex().flex_col().gap_2().w(px(250.)).flex_none();
    steps = steps.child(section_label(tr("ui.cockpit.steps")));
    for (ix, step) in exec.steps.iter().enumerate() {
        let visual = viewmodel::step_visual(step);
        let current = ix == exec.current_step;
        steps = steps.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(step_box(visual, (ix + 1).to_string()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(if current {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .child(step.id.to_string()),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::step_meta(step)),
                        ),
                ),
        );
    }
    // Agent lanes.
    let mut lanes = div().flex().flex_col().flex_1().min_w_0().gap_2();
    lanes = lanes.child(section_label(tr("ui.cockpit.lanes")));
    if exec.lanes.is_empty() {
        lanes = lanes.child(muted(tr("ui.cockpit.no_lanes")));
    }
    for lane in &exec.lanes {
        let total: f32 = lane
            .blocks
            .iter()
            .map(|(_, w)| *w as f32)
            .sum::<f32>()
            .max(1.0);
        let (status, status_color) = viewmodel::lane_status_text(&lane.status);
        let track = div()
            .flex()
            .flex_1()
            .h(px(12.))
            .rounded(px(4.))
            .bg(c(theme::COLUMN))
            .overflow_hidden()
            .children(lane.blocks.iter().map(|(kind, w)| {
                div()
                    .h_full()
                    .w(relative(*w as f32 / total))
                    .bg(c(viewmodel::block_color(*kind)))
            }));
        lanes = lanes.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(120.))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(lane.name.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(lane.harness.clone()),
                        ),
                )
                .child(track)
                .child(
                    div()
                        .w(px(150.))
                        .flex_none()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(status_color))
                        .child(status),
                ),
        );
    }
    div()
        .flex()
        .flex_none()
        .gap_6()
        .px_5()
        .py_4()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(steps)
        .child(lanes)
}

// ---------------------------------------------------------------- tabs

fn tabs_panel(
    shell: &mut Shell,
    exec: &ExecutionView,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let current = shell.cockpit.tab;
    let tab_button = |tab: Tab, id: &'static str, key: &'static str, cx: &mut Context<Shell>| {
        self::tab(id, tr(key), current == tab).on_click(cx.listener(move |this, _, _, cx| {
            this.cockpit.tab = tab;
            cx.notify();
        }))
    };
    let mut tabs = div()
        .flex()
        .flex_none()
        .px_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(tab_button(Tab::Log, "tab-log", "ui.cockpit.tab.log", cx))
        .child(tab_button(Tab::Diff, "tab-diff", "ui.cockpit.tab.diff", cx))
        .child(tab_button(
            Tab::Artifacts,
            "tab-artifacts",
            "ui.cockpit.tab.artifacts",
            cx,
        ))
        .child(tab_button(
            Tab::Scratchpad,
            "tab-scratchpad",
            "ui.cockpit.tab.scratchpad",
            cx,
        ));
    if let Some(agent) = shell.cockpit.chat_agent.clone() {
        tabs = tabs.child(
            self::tab(
                "tab-chat",
                trf("ui.cockpit.tab.chat", &[("agent", agent)]),
                current == Tab::Chat,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.tab = Tab::Chat;
                cx.notify();
            })),
        );
    }
    let content = match current {
        Tab::Log => log_tab(shell, cx).into_any_element(),
        Tab::Diff => diff_tab(shell, exec, cx).into_any_element(),
        Tab::Artifacts => artifacts_tab(shell, exec, cx).into_any_element(),
        Tab::Scratchpad => scratchpad_tab(shell).into_any_element(),
        Tab::Chat => chat_tab(shell, cx).into_any_element(),
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .child(tabs)
        .child(div().flex_1().min_h_0().flex().flex_col().child(content))
        .child(message_bar(shell, exec, window, cx))
}

fn log_tab(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let state = &shell.cockpit;
    let count = state.rows.len();
    if state.follow {
        state.log_scroll.scroll_to_bottom();
    }
    let view = cx.entity();
    let list = uniform_list("log-rows", count, move |range, _, cx| {
        let rows = &view.read(cx).cockpit.rows;
        range
            .filter_map(|ix| rows.get(ix).map(|row| log_row_element(ix, row)))
            .collect::<Vec<_>>()
    })
    .track_scroll(&state.log_scroll)
    .flex_1()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG))
    .text_color(c(theme::TEXT));

    let scroll = state.log_scroll.clone();
    let log_box = div()
        .id("log-box")
        .track_focus(&state.log_focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.cockpit.log_focus.focus(window, cx);
            }),
        )
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
            let dy = event.delta.pixel_delta(px(theme::ROW_HEIGHT)).y;
            if dy > px(0.) {
                this.cockpit.follow = false;
            } else if scroll.is_scrolled_to_end() == Some(true) {
                this.cockpit.follow = true;
            }
            cx.notify();
        }))
        .child(list);

    let follow = state.follow;
    let copied = state.copied;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .child(muted(trn("ui.log.lines", count)))
                .child(div().flex_1())
                .child(
                    button(
                        "follow",
                        if follow {
                            tr("ui.log.following")
                        } else {
                            tr("ui.log.back_to_live")
                        },
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cockpit.follow = true;
                        cx.notify();
                    })),
                )
                .child(
                    button(
                        "copy-all",
                        if copied {
                            tr("ui.log.copied")
                        } else {
                            tr("ui.log.copy_all")
                        },
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The whole journal, not only the rows currently rendered.
                        let text = viewmodel::log_to_text(&this.cockpit.entries);
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.cockpit.copied = true;
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            let _ = this.update(cx, |shell, cx| {
                                shell.cockpit.copied = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    })),
                ),
        )
        .child(log_box)
}

fn log_row_element(ix: usize, row: &LogRow) -> Div {
    let highlights = vec![
        (
            row.time.clone(),
            HighlightStyle {
                color: Some(c(theme::PLACEHOLDER)),
                ..Default::default()
            },
        ),
        (
            row.kind.clone(),
            HighlightStyle {
                color: Some(c(row.kind_color)),
                ..Default::default()
            },
        ),
    ];
    div()
        .h(px(theme::ROW_HEIGHT))
        .w_full()
        .px_4()
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            SelectableText::new(("log-line", ix), row.text.clone())
                .document_order(ix as u64)
                .highlights(highlights),
        )
}

fn diff_tab(shell: &mut Shell, exec: &ExecutionView, cx: &mut Context<Shell>) -> impl IntoElement {
    let state = &shell.cockpit;
    let count = state.diff_lines.len();
    if count == 0 {
        return empty_state(tr("ui.diff.empty")).into_any_element();
    }
    let view = cx.entity();
    let list = uniform_list("diff-rows", count, move |range, _, cx| {
        let lines = &view.read(cx).cockpit.diff_lines;
        range
            .filter_map(|ix| lines.get(ix).map(diff_row_element))
            .collect::<Vec<_>>()
    })
    .track_scroll(&state.diff_scroll)
    .flex_1()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG));
    let stats = &exec.diff_stats;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(div().px_4().py_2().child(muted(trf(
            "ui.diff.stats",
            &[
                ("files", stats.files.to_string()),
                ("added", stats.added.to_string()),
                ("removed", stats.removed.to_string()),
            ],
        ))))
        .child(list)
        .into_any_element()
}

pub fn diff_row_element(line: &DiffLine) -> Div {
    let (bg, fg) = viewmodel::diff_colors(line.kind);
    let number = |n: Option<u32>| {
        div()
            .w(px(40.))
            .flex_none()
            .text_color(c(theme::PLACEHOLDER))
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let mut row = div()
        .h(px(theme::ROW_HEIGHT))
        .w_full()
        .px_4()
        .flex()
        .items_center()
        .gap_2()
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(c(bg))
        .text_color(c(fg));
    if line.kind == DiffKind::Hunk {
        return row
            .font_weight(FontWeight::SEMIBOLD)
            .child(line.text.clone());
    }
    row = row
        .child(number(line.old_no))
        .child(number(line.new_no))
        .child(
            div()
                .w(px(12.))
                .flex_none()
                .child(viewmodel::diff_sign(line.kind)),
        )
        .child(line.text.clone());
    row
}

fn artifacts_tab(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let selected = shell
        .cockpit
        .artifact
        .as_ref()
        .map(|(name, _)| name.clone());
    let mut list = div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(240.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER));
    if exec.artifacts.is_empty() {
        list = list.child(muted(tr("ui.artifact.none")));
    }
    for artifact in &exec.artifacts {
        let name = artifact.name.clone();
        let exec_id = exec.id.clone();
        let is_selected = selected.as_deref() == Some(artifact.name.as_str());
        let mut row = div()
            .id(format!("artifact-{}", artifact.name))
            .flex()
            .flex_col()
            .px_2()
            .py(px(6.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| {
                let (exec, wanted) = (exec_id.clone(), name.clone());
                let shown = name.clone();
                this.call(
                    window,
                    cx,
                    move |client| client.artifact(&exec, &wanted),
                    move |this, text, _, _| this.cockpit.artifact = Some((shown, text)),
                );
            }))
            .child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(FontWeight::MEDIUM)
                    .child(artifact.name.clone()),
            )
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(trf(
                        "ui.artifact.produced_by",
                        &[(
                            "who",
                            viewmodel::producer_label(&artifact.produced_by).to_string(),
                        )],
                    )),
            );
        if is_selected {
            row = row.bg(c(theme::SURFACE_MUTED));
        }
        list = list.child(row);
    }
    let body = match &shell.cockpit.artifact {
        Some((_, text)) => div()
            .id("artifact-body")
            .flex_1()
            .p_4()
            .overflow_y_scroll()
            .child(mono_block(text.clone()))
            .into_any_element(),
        None => empty_state(tr("ui.artifact.pick")).into_any_element(),
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .child(list)
        .child(div().flex_1().min_w_0().flex().flex_col().child(body))
}

fn scratchpad_tab(shell: &Shell) -> impl IntoElement {
    let text = &shell.cockpit.scratchpad;
    if text.trim().is_empty() {
        return empty_state(tr("ui.scratchpad.empty")).into_any_element();
    }
    div()
        .id("scratchpad")
        .flex_1()
        .p_4()
        .overflow_y_scroll()
        .child(mono_block(text.clone()))
        .into_any_element()
}

fn chat_tab(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let (Some(transcript), Some(exec)) = (
        shell.cockpit.transcript.as_ref(),
        shell.cockpit.exec.as_ref(),
    ) else {
        return empty_state(tr("ui.chats.empty")).into_any_element();
    };
    let messages = viewmodel::chat_messages(&transcript.entries);
    let busy = transcript.live.is_some_and(|l| l.busy);
    let source = AttachmentSource::Execution(exec.id.clone());
    conversation::bubbles(
        &messages,
        busy,
        "agent-chat",
        &source,
        &shell.store.thumbs,
        answer_permission,
        cx,
    )
    .into_any_element()
}

fn message_bar(
    shell: &mut Shell,
    _exec: &ExecutionView,
    _window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let state = &shell.cockpit;
    let count = state.sessions.len();
    let session = state.target_session();
    let agent = session
        .map(|s| s.agent.clone())
        .unwrap_or_else(|| tr("ui.cockpit.message.no_agent").to_string());
    let hint = session.and_then(|s| {
        viewmodel::message_hint(s.live.as_ref(), false, !state.message.images.is_empty())
    });
    let target = div().flex().flex_none().px_4().pt_3().child(
        div()
            .id("message-target")
            .px(px(10.))
            .h(px(28.))
            .flex()
            .items_center()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_MUTED))
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if count > 0 {
                    this.cockpit.target = (this.cockpit.target + 1) % count;
                }
                cx.notify();
            }))
            .child(trf("ui.cockpit.message.to", &[("agent", agent)])),
    );
    div()
        .flex()
        .flex_none()
        .flex_col()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(target)
        .child(conversation::render(
            &state.message,
            "cockpit-message",
            composer,
            send_message,
            hint,
            cx,
        ))
}

/// The agents of the execution, each with a button that opens its conversation.
fn sessions_section(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut section = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.cockpit.sessions")));
    if shell.cockpit.sessions.is_empty() {
        return section.child(muted(tr("ui.cockpit.no_sessions")));
    }
    for (n, session) in shell.cockpit.sessions.iter().enumerate() {
        let agent = session.agent.clone();
        let dot = if session.live.is_some() {
            theme::SUCCESS
        } else {
            theme::TEXT_SUBTLE
        };
        let detail = match &session.model {
            Some(model) => format!("{} · {} · {}", session.step, session.harness, model),
            None => format!("{} · {}", session.step, session.harness),
        };
        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().size(px(7.)).rounded_full().bg(c(dot)))
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(session.agent.clone()),
                        ),
                )
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(detail),
                )
                .child(
                    button(
                        SharedString::from(format!("open-chat-{n}")),
                        tr("ui.cockpit.open_chat"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cockpit.open_chat(&agent, &mut this.store);
                        cx.notify();
                    })),
                ),
        );
    }
    section
}

// ---------------------------------------------------------------- right column

fn side_panel(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let mut panel = div()
        .id("side-panel")
        .flex()
        .flex_col()
        .gap_3()
        .flex_none()
        .w(px(270.))
        .p_4()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    if let Some(next) = &exec.next_decision {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(theme::radius())
                .bg(theme::accent_soft())
                .border_1()
                .border_color(c(theme::ACCENT))
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                        .child(tr("ui.cockpit.next_decision")),
                )
                .child(div().text_size(px(theme::TEXT_SECONDARY)).child(trf(
                    "ui.cockpit.next_decision_body",
                    &[
                        ("step", next.step.to_string()),
                        ("minutes", next.in_minutes.to_string()),
                    ],
                ))),
        );
    }
    let waiting: Vec<_> = shell
        .store
        .inbox
        .iter()
        .filter(|d| d.execution == exec.id)
        .collect();
    if !waiting.is_empty() {
        panel = panel.child(
            button(
                "answer-now",
                trn("ui.cockpit.answer_now", waiting.len()),
                BtnKind::Primary,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Inbox, window, cx))),
        );
    }
    panel = panel.child(sessions_section(shell, cx));
    panel = panel.child(section_label(tr("ui.cockpit.checkpoints")));
    if exec.checkpoints.is_empty() {
        panel = panel.child(muted(tr("ui.cockpit.no_checkpoints")));
    }
    for checkpoint in &exec.checkpoints {
        let id = checkpoint.id.clone();
        let exec_id = exec.id.clone();
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .font_weight(FontWeight::MEDIUM)
                        .child(viewmodel::checkpoint_label(&checkpoint.label)),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::format_age(checkpoint.minutes_ago)),
                        )
                        .child(
                            div()
                                .id(format!("goback-{}", checkpoint.id))
                                .text_size(px(theme::TEXT_META))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c(theme::LINK))
                                .cursor_pointer()
                                .hover(|s| s.text_color(c(theme::LINK_HOVER)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let (exec, checkpoint) = (exec_id.clone(), id.clone());
                                    this.call(
                                        window,
                                        cx,
                                        move |client| {
                                            client
                                                .control(&exec, ControlAction::GoBackTo(checkpoint))
                                        },
                                        |_, _, _, _| {},
                                    );
                                }))
                                .child(tr("ui.cockpit.go_back_here")),
                        ),
                ),
        );
    }
    panel
}
