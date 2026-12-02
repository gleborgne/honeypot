//! Task cockpit (Main.dc.html): task list, step timeline, agent lanes, tabs Log / Diff /
//! Artifacts / Scratchpad, message bar, checkpoints, artifacts and the "next decision" callout.

use std::time::Duration;

use gpui_kit::base::SelectableText;
use gpui_kit::*;
use honeypot_core::{ExecutionId, RequestId, StepState, TaskId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::layout::{self, Breakpoint};
use crate::screens::conversation::{self, Composer};
use crate::screens::inbox;
use crate::screens::launch::LaunchDialog;
use crate::screens::lifecycle::{self, LifecycleState};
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
    /// History, confirmations and the "why" of the execution (`screens/lifecycle.rs`).
    pub life: LifecycleState,
    /// Keyboard focus of the task list (J / K move the selection).
    pub list_focus: FocusHandle,
    list_scroll: ScrollHandle,
    /// Scroll the selected task into view at the next render (after J / K).
    reveal_task: bool,
    steps_scroll: ScrollHandle,
    /// Scroll the current step into view at the next render (a task was opened).
    reveal_step: bool,
    /// Compact windows: the side panel shows over the work area.
    side_open: bool,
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
            life: LifecycleState::default(),
            list_focus: cx.focus_handle(),
            list_scroll: ScrollHandle::new(),
            reveal_task: false,
            steps_scroll: ScrollHandle::new(),
            reveal_step: true,
            side_open: false,
        }
    }

    /// Same selection, fresh inputs and translated rows (after a language switch).
    pub fn rebuilt(&self, store: &mut Store, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut fresh = Self::new(window, cx);
        fresh.tab = self.tab;
        fresh.life.notice_dismissed = self.life.notice_dismissed;
        fresh.side_open = self.side_open;
        if let Some(task) = self.selected.clone() {
            fresh.select(&task, store, window, cx);
        }
        fresh.target = self.target;
        fresh.chat_agent = self.chat_agent.clone();
        fresh.life.viewing = self.life.viewing.clone();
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
            self.life.reset();
            self.target = 0;
            self.chat_agent = None;
            if self.tab == Tab::Chat {
                self.tab = Tab::Log;
            }
        }
        self.selected = Some(task.clone());
        self.reveal_step = true;
        self.artifact = None;
        self.follow = true;
        self.reload(store);
    }

    /// Reloads the execution of the selected task and its heavy parts (log, diff, scratchpad).
    pub fn reload(&mut self, store: &mut Store) {
        let Some(task) = self.selected.clone() else {
            return;
        };
        self.exec = match self.life.viewing.clone() {
            Some(older) => {
                let exec = store.client.execution_by_id(&task, &older);
                // While the cache loads, keep the older execution on screen.
                store
                    .keep(exec)
                    .or_else(|| self.exec.take().filter(|e| e.id == older))
            }
            None => {
                let exec = store.client.execution(&task);
                store.keep(exec).flatten()
            }
        };
        self.life.reload(&task, store);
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
    layout::claim_focus(shell, &shell.cockpit.list_focus, window, cx);

    let rail = layout::list_rail(window);
    div()
        .size_full()
        .flex()
        .child(task_list(shell, rail, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .children(lifecycle::interrupted_notice(shell, cx))
                .child(main_area(shell, window, cx)),
        )
        .into_any_element()
}

// ---------------------------------------------------------------- left column

/// The tasks of the list, in display order.
fn listed_tasks(shell: &Shell) -> Vec<TaskId> {
    let project = shell.project.as_ref().map(|p| p.as_str().to_owned());
    viewmodel::group_tasks(&shell.store.tasks, &shell.store.inbox, project.as_deref())
        .into_iter()
        .flat_map(|(_, cards)| cards.into_iter().map(|card| card.id.clone()))
        .collect()
}

actions!(cockpit, [NextTask, PreviousTask]);

/// J / K in the task list: the next or the previous task. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("TaskList && !Input");
    vec![
        KeyBinding::new("j", NextTask, ctx),
        KeyBinding::new("k", PreviousTask, ctx),
    ]
}

/// J / K: opens the next or the previous task of the list.
fn move_selection(shell: &mut Shell, step: isize, window: &mut Window, cx: &mut Context<Shell>) {
    let tasks = listed_tasks(shell);
    if tasks.is_empty() {
        return;
    }
    let next = match shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|s| tasks.iter().position(|t| t == s))
    {
        Some(ix) => (ix as isize + step).clamp(0, tasks.len() as isize - 1) as usize,
        None => 0,
    };
    let id = tasks[next].clone();
    shell.cockpit.reveal_task = true;
    shell.open_task(&id, window, cx);
}

fn task_list(shell: &mut Shell, width: Pixels, cx: &mut Context<Shell>) -> impl IntoElement {
    let project = shell.project.as_ref().map(|p| p.as_str().to_owned());
    let groups = viewmodel::group_tasks(&shell.store.tasks, &shell.store.inbox, project.as_deref());
    let your_turn = shell.your_turn();
    let selected = shell.cockpit.selected.clone();
    let reveal = std::mem::take(&mut shell.cockpit.reveal_task);
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .overflow_y_scroll()
        .track_scroll(&shell.cockpit.list_scroll)
        .flex_1()
        .min_h_0()
        .w_full();
    let mut child_ix = 0;
    for (group, cards) in groups {
        // "Waiting for you": the count of the header badge and the Home, in the same words.
        // "In progress": the header counters, "2 actifs · 2 en attente".
        let count = match group {
            viewmodel::TaskGroup::WaitingForYou => viewmodel::your_turn_text(your_turn),
            viewmodel::TaskGroup::InProgress => {
                let live = viewmodel::live_counts(&cards, None);
                if live.waiting_slot == 0 {
                    cards.len().to_string()
                } else {
                    let (active, waiting) = viewmodel::live_counts_texts(live);
                    format!("{active} · {waiting}")
                }
            }
            _ => cards.len().to_string(),
        };
        list = list.child(div().mt_2().child(section_label(format!(
            "{} · {count}",
            tr(group.title_key()),
        ))));
        child_ix += 1;
        for card in cards {
            let id = card.id.clone();
            let is_selected = selected.as_ref() == Some(&card.id);
            if is_selected && reveal {
                shell.cockpit.list_scroll.scroll_to_item(child_ix);
            }
            let meta = viewmodel::join_meta([card.project_label(), viewmodel::task_meta(&card)]);
            let tip = vec![SharedString::from(card.title.clone()), meta.clone().into()];
            let mut row = focusable(div().id(format!("task-{}", card.id)))
                .flex()
                .gap_2()
                .px_2()
                .py(px(7.))
                .rounded(theme::radius_small())
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx)))
                .child({
                    // The state's shape and family color (DESIGN.md "States → colors").
                    let state = viewmodel::task_state(&card);
                    div().mt(px(2.)).child(icon_colored(
                        state.icon(),
                        ICON_SMALL,
                        state.family().color(),
                    ))
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(card.title.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(meta),
                        ),
                );
            if is_selected {
                row = row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER));
            }
            list = list.child(with_tooltip_lines(row, tip));
            child_ix += 1;
        }
    }
    list = list.child(super::close_task::closed_section(shell, cx));
    div()
        .id("task-rail")
        .flex_none()
        .w(width)
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .key_context("TaskList")
        .track_focus(&shell.cockpit.list_focus)
        .on_action(
            cx.listener(|this, _: &NextTask, window, cx| move_selection(this, 1, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &PreviousTask, window, cx| move_selection(this, -1, window, cx)),
        )
        .flex()
        .flex_col()
        // The Tasks section: this list or the kanban.
        .child(
            div()
                .flex_none()
                .px_3()
                .pt_3()
                .child(super::tasks::view_toggle(super::tasks::TasksView::List, cx)),
        )
        .child(list)
}

// ---------------------------------------------------------------- main area

fn main_area(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> impl IntoElement {
    let Some(task_id) = shell.cockpit.selected.clone() else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state_icon(
                AppIcon::Workflow,
                tr("ui.cockpit.no_task"),
            ))
            .into_any_element();
    };
    let Some(card) = shell.store.task(&task_id).cloned() else {
        return div()
            .flex_1()
            .flex()
            .child(empty_state_icon(
                AppIcon::Workflow,
                tr("ui.cockpit.no_task"),
            ))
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
                    .items_center()
                    .gap_2()
                    .child(
                        icon_button(
                            "edit-todo",
                            AppIcon::Edit,
                            tr("ui.cockpit.edit"),
                            IconBtnKind::Ghost,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                crate::screens::new_task::open_edit(this, &edit_task, window, cx)
                            },
                        )),
                    )
                    .child(
                        button_with_icon(
                            "launch-todo",
                            AppIcon::Play,
                            tr("ui.cockpit.launch"),
                            BtnKind::Primary,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.launch = Some(LaunchDialog::for_task(&launch_task, &this.store));
                            cx.notify();
                        })),
                    ),
            )
            .into_any_element();
    };

    let older = shell.cockpit.life.viewing.is_some();
    let compact = Breakpoint::of(window) == Breakpoint::Compact;
    let panel_width = layout::side_panel(window);
    // The step rail never takes more than ~45% of the work area: the log stays the largest
    // block whatever the number of steps.
    // What waits for the human on this run, on top: the decision card with its buttons, the
    // same as in the inbox.
    let waiting: Vec<Decision> = if older {
        vec![]
    } else {
        shell
            .store
            .inbox
            .iter()
            .filter(|d| d.execution == exec.id)
            .cloned()
            .collect()
    };
    let decisions = decision_cards(shell, &waiting, window, cx);
    let rail_share = if waiting.is_empty() { 0.45 } else { 0.25 };
    let rail_max = ((layout::viewport_height(window) - 150.) * rail_share).max(120.);
    let mut work = div().relative().flex_1().min_h_0().flex().child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(lanes_and_steps(shell, &exec, rail_max))
            .child(tabs_panel(shell, &exec, window, cx)),
    );
    if !compact {
        work = work.child(side_panel(shell, &exec, panel_width, cx));
    } else if shell.cockpit.side_open {
        work = work.child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .flex()
                .bg(c(theme::BG))
                .shadow_lg()
                .child(side_panel(shell, &exec, panel_width, cx)),
        );
    }
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
        .child(header(shell, &card, &exec, compact, cx))
        .children(older.then(|| lifecycle::older_banner(cx)))
        .children(lifecycle::error_line(shell, cx))
        .children(lifecycle::reason_panel(shell, &exec, cx))
        .children(decisions)
        .child(work)
        .into_any_element()
}

/// The decisions of the run, each as its inbox card, in a band above the work area. It
/// scrolls past half the window so the log stays visible.
fn decision_cards(
    shell: &mut Shell,
    waiting: &[Decision],
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if waiting.is_empty() {
        return None;
    }
    let mut band = div()
        .id("cockpit-decisions")
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .px_5()
        .py_3()
        .max_h(px(layout::viewport_height(window) * 0.5))
        .overflow_y_scroll()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .bg(theme::accent_soft())
        .child(section_label_icon(
            AppIcon::HumanGate,
            tr("ui.cockpit.your_decision"),
        ));
    for decision in waiting {
        band = band.child(div().max_w(px(960.)).child(inbox::decision_card(
            shell,
            decision,
            inbox::CardOptions {
                selected: false,
                links: false,
            },
            window,
            cx,
        )));
    }
    Some(band)
}

fn header(
    shell: &Shell,
    card: &TaskCard,
    exec: &ExecutionView,
    compact: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let (bg, fg, dot) = viewmodel::status_colors(exec.status);
    let mode = match exec.mode {
        WorkMode::Worktree => tr("ui.mode.worktree"),
        WorkMode::CurrentBranch => tr("ui.mode.current_branch"),
    };
    let branch = exec.branch.clone().unwrap_or_default();
    // An older execution is only read: the actions apply to the latest one.
    let actions = if shell.cockpit.life.viewing.is_some() {
        div()
    } else {
        lifecycle::action_bar(shell, card, exec, cx)
    };
    let meta = viewmodel::join_meta([
        card.project_label(),
        exec.orchestration.clone(),
        mode.to_string(),
        branch,
        lifecycle::header_meta(exec),
    ]);
    let open = shell.cockpit.side_open;
    let toggle = compact.then(|| {
        let label = if open {
            tr("ui.cockpit.details.hide")
        } else {
            tr("ui.cockpit.details.show")
        };
        let button = icon_button("toggle-details", AppIcon::Info, label, IconBtnKind::Ghost);
        let button = if open {
            button.bg(c(theme::SURFACE_MUTED))
        } else {
            button
        };
        button.on_click(cx.listener(|this, _, _, cx| {
            this.cockpit.side_open = !this.cockpit.side_open;
            cx.notify();
        }))
    });
    div()
        .flex()
        .flex_wrap()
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
                .min_w(px(240.))
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(card.title.clone()),
                )
                .child(with_tooltip(
                    div()
                        .id("exec-meta")
                        .truncate()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(meta.clone()),
                    meta.into(),
                )),
        )
        .child(chip(
            tr(viewmodel::status_label_key(exec.status)),
            bg,
            fg,
            Some(dot),
        ))
        .child(actions)
        .children(toggle)
}

/// The agents of a step (harness, model, who it may call) and why it waits for a slot.
fn step_extra(exec: &ExecutionView, step: &StepView) -> Vec<Div> {
    let line = |text: String, color: u32| {
        div()
            .text_size(px(theme::TEXT_META))
            .text_color(c(color))
            .child(text)
    };
    let mut lines = Vec::new();
    if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
        let (main, calls) = viewmodel::step_agents_text(agents);
        lines.extend(main.map(|t| line(t, theme::TEXT_STRONG_MUTED)));
        lines.extend(calls.map(|t| line(t, theme::TEXT_SUBTLE)));
    }
    for queued in exec
        .queue
        .iter()
        .filter(|q| q.step.as_ref() == Some(&step.id))
    {
        lines.push(line(viewmodel::queue_text(queued), theme::LINK));
    }
    lines
}

/// How a step of the timeline looks: its marker, its band, how loud its text is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StepLook {
    Done,
    Failed,
    /// The step that runs now: blue band and a live dot.
    Live,
    /// A human gate waiting for the user: accent band.
    Yours,
    /// Not reached yet: muted.
    Upcoming,
}

fn step_look(step: &StepView) -> StepLook {
    match viewmodel::step_visual(step) {
        viewmodel::StepVisual::Done => StepLook::Done,
        viewmodel::StepVisual::Failed => StepLook::Failed,
        viewmodel::StepVisual::Running => StepLook::Live,
        viewmodel::StepVisual::Human if step.state == StepState::WaitingHuman => StepLook::Yours,
        viewmodel::StepVisual::Human | viewmodel::StepVisual::Todo => StepLook::Upcoming,
    }
}

/// The 22px round marker of a step: a check when done, a cross when failed, a hand for a
/// human gate, else its number.
fn step_marker(look: StepLook, step: &StepView, number: usize) -> Div {
    let base = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded_full()
        .text_size(px(theme::TEXT_META))
        .font_weight(FontWeight::SEMIBOLD);
    let human = step.kind == StepKind::HumanGate;
    match look {
        StepLook::Done => base.bg(c(theme::SUCCESS_BG)).child(icon_colored(
            AppIcon::Check,
            ICON_SMALL,
            theme::SUCCESS,
        )),
        StepLook::Failed => base.bg(c(theme::DANGER_BG)).child(icon_colored(
            AppIcon::Close,
            ICON_SMALL,
            theme::DANGER,
        )),
        StepLook::Live => base
            .bg(c(theme::RUNNING))
            .text_color(c(theme::SURFACE))
            .child(number.to_string()),
        StepLook::Yours => base.bg(c(theme::ACCENT)).child(icon_colored(
            AppIcon::HumanGate,
            ICON_SMALL,
            theme::TEXT,
        )),
        StepLook::Upcoming if human => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(icon_colored(AppIcon::HumanGate, 12., theme::TEXT_SUBTLE)),
        StepLook::Upcoming => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(number.to_string()),
    }
}

/// "Running" with a pulsing dot, or "Your turn": the badge of the current step.
fn step_badge(look: StepLook, ix: usize) -> Option<AnyElement> {
    let pill = |bg: u32, fg: u32| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1p5()
            .py(px(1.))
            .rounded_full()
            .bg(c(bg))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(fg))
    };
    match look {
        StepLook::Live => Some(
            pill(theme::SURFACE, theme::RUNNING_TEXT)
                .child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(c(theme::RUNNING))
                        .with_animation(
                            ("step-live", ix),
                            Animation::new(Duration::from_millis(1400))
                                .repeat()
                                .with_max_fps(24.)
                                .with_easing(pulsating_between(0.25, 1.0)),
                            |dot, delta| dot.opacity(delta),
                        ),
                )
                .child(tr("ui.icons.step_live"))
                .into_any_element(),
        ),
        StepLook::Yours => Some(
            pill(theme::SURFACE, theme::ACCENT_TEXT_ON_SOFT)
                .child(tr("ui.icons.step_yours"))
                .into_any_element(),
        ),
        _ => None,
    }
}

/// A step of the timeline, on one line. The current step sits in a colored band with its
/// detail (kind, agents, queue) so it is seen at once; the others keep their detail in a
/// tooltip, so the rail stays short.
fn step_row(
    exec: &ExecutionView,
    ix: usize,
    step: &StepView,
    now: jiff::Timestamp,
) -> Stateful<Div> {
    let look = step_look(step);
    // How long an ended step ran, muted at the end of its line.
    let took = viewmodel::step_duration(step);
    let (name_color, weight) = match look {
        StepLook::Live | StepLook::Yours => (theme::TEXT, FontWeight::SEMIBOLD),
        StepLook::Failed => (theme::DANGER, FontWeight::MEDIUM),
        StepLook::Done => (theme::TEXT_STRONG_MUTED, FontWeight::NORMAL),
        StepLook::Upcoming => (theme::TEXT_SUBTLE, FontWeight::NORMAL),
    };
    let detailed = matches!(look, StepLook::Live | StepLook::Yours | StepLook::Failed);
    let mut body = div().flex().flex_col().flex_1().min_w_0().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(22.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(weight)
                    .text_color(c(name_color))
                    .child(step.id.to_string()),
            )
            .children(took.clone().map(|took| {
                div()
                    .flex_none()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(took)
            }))
            .children(step_badge(look, ix)),
    );
    if detailed {
        // The step on now says since when: "started 5 min ago".
        let meta = viewmodel::join_meta([
            viewmodel::step_meta(step),
            viewmodel::step_started_text(step, now).unwrap_or_default(),
        ]);
        body = body
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(meta),
            )
            .children(step_extra(exec, step));
    }
    let row = div()
        .id(("step", ix))
        .flex()
        .flex_none()
        .items_start()
        .gap_2()
        .px_2()
        .py(px(3.))
        .rounded(theme::radius_small())
        .border_1()
        .child(step_marker(look, step, ix + 1))
        .child(body);
    let row = match look {
        StepLook::Live => row.bg(c(theme::RUNNING_BG)).border_color(c(theme::RUNNING)),
        StepLook::Yours => row.bg(theme::accent_soft()).border_color(c(theme::ACCENT)),
        _ => row.border_color(gpui_kit::transparent_black()),
    };
    if detailed {
        return row;
    }
    let mut tip = vec![viewmodel::step_meta(step)];
    if let Some(took) = took {
        tip.push(trf("ui.cockpit.step_took", &[("duration", took)]).to_string());
    }
    if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
        let (main, calls) = viewmodel::step_agents_text(agents);
        tip.extend(main);
        tip.extend(calls);
    }
    with_tooltip(row, tip.join("\n").into())
}

/// The right column of a lane: its status, then when it last did something (muted; stronger,
/// with an alert icon, when a working agent stays silent for long). Never the accent color:
/// it is kept for "your turn".
fn lane_status(
    lane: &LaneView,
    ix: usize,
    status: String,
    status_color: u32,
    now: jiff::Timestamp,
) -> Stateful<Div> {
    let mut column = div()
        .id(("lane-status", ix))
        .w(px(150.))
        .flex_none()
        .flex()
        .flex_col()
        .text_size(px(theme::TEXT_META))
        .child(div().truncate().text_color(c(status_color)).child(status));
    let Some(activity) = viewmodel::lane_activity(lane, now) else {
        return column;
    };
    let line = div()
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .children(
            activity
                .idle
                .then(|| icon_colored(AppIcon::CircleAlert, 12., theme::TEXT)),
        )
        .child(div().truncate().child(activity.text));
    let line = if activity.idle {
        line.text_color(c(theme::TEXT))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        line.text_color(c(theme::TEXT_SUBTLE))
    };
    column = column.child(line);
    with_tooltip(column, activity.tip.into())
}

fn lanes_and_steps(shell: &mut Shell, exec: &ExecutionView, max_height: f32) -> impl IntoElement {
    // Step timeline, with its own scroll: the current step is brought into view.
    let mut steps = div()
        .id("steps")
        .flex()
        .flex_col()
        .gap(px(2.))
        .w(px(250.))
        .flex_none()
        .overflow_y_scroll()
        .track_scroll(&shell.cockpit.steps_scroll);
    steps = steps.child(div().pb_1().child(section_label(tr("ui.cockpit.steps"))));
    // Times are relative to the render: the live reload repaints them every few seconds.
    let now = jiff::Timestamp::now();
    for (ix, step) in exec.steps.iter().enumerate() {
        steps = steps.child(step_row(exec, ix, step, now));
    }
    if std::mem::take(&mut shell.cockpit.reveal_step) && !exec.steps.is_empty() {
        // Child 0 is the heading.
        let current = exec.current_step.min(exec.steps.len() - 1);
        shell.cockpit.steps_scroll.scroll_to_item(current + 1);
    }
    // Agent lanes.
    let mut lanes = div()
        .id("lanes")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_2()
        .overflow_y_scroll();
    lanes = lanes.child(section_label(tr("ui.cockpit.lanes")));
    if exec.lanes.is_empty() {
        lanes = lanes.child(muted(tr("ui.cockpit.no_lanes")));
    }
    // Agents waiting for a slot outside a known step.
    for queued in exec.queue.iter().filter(|q| q.step.is_none()) {
        lanes = lanes.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::LINK))
                .child(viewmodel::queue_text(queued)),
        );
    }
    for (lane_ix, lane) in exec.lanes.iter().enumerate() {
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
            .min_w(px(60.))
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
                .flex_none()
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
                                .truncate()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(lane.name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(lane.harness.clone()),
                        ),
                )
                .child(track)
                .child(lane_status(lane, lane_ix, status, status_color, now)),
        );
    }
    div()
        .flex()
        .flex_none()
        .max_h(px(max_height))
        .gap_6()
        .px_5()
        .py_3()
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
        .min_h(px(240.))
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
                    button_with_icon(
                        "follow",
                        AppIcon::FollowLive,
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
                    if copied {
                        icon_button(
                            "copy-all",
                            AppIcon::Check,
                            tr("ui.log.copied"),
                            IconBtnKind::Ghost,
                        )
                        .text_color(c(theme::SUCCESS))
                    } else {
                        icon_button(
                            "copy-all",
                            AppIcon::Copy,
                            tr("ui.log.copy_all"),
                            IconBtnKind::Ghost,
                        )
                    }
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
                .items_center()
                .gap_2()
                .pl_2()
                .pr_1()
                .py_1p5()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(div().flex_none().size(px(7.)).rounded_full().bg(c(dot)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(session.agent.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(detail),
                        ),
                )
                .child(
                    icon_button(
                        SharedString::from(format!("open-chat-{n}")),
                        AppIcon::Chat,
                        trf(
                            "ui.icons.open_chat_with",
                            &[("agent", session.agent.clone())],
                        ),
                        IconBtnKind::Ghost,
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
    width: Pixels,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let mut panel = div()
        .id("side-panel")
        .flex()
        .flex_col()
        .gap_3()
        .flex_none()
        .w(width)
        .h_full()
        .p_4()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    let older = shell.cockpit.life.viewing.is_some();
    panel = panel
        .child(lifecycle::task_section(shell, cx))
        .child(lifecycle::history_section(shell, &exec.id, cx));
    if let Some(next) = &exec.next_decision {
        panel = panel.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_SOFT))
                .border_1()
                .border_color(c(theme::BORDER))
                // Neutral until it is the user's turn: the accent is kept for "your turn".
                .child(section_label_icon(
                    AppIcon::HumanGate,
                    tr("ui.cockpit.next_decision"),
                ))
                .child(div().text_size(px(theme::TEXT_SECONDARY)).child(trf(
                    "ui.cockpit.next_decision_body",
                    &[
                        ("step", next.step.to_string()),
                        ("minutes", next.in_minutes.to_string()),
                    ],
                ))),
        );
    }
    panel = panel.children(workdirs_section(exec, cx));
    panel = panel.child(sessions_section(shell, cx));
    panel = panel.child(section_label(tr("ui.cockpit.checkpoints")));
    if exec.checkpoints.is_empty() {
        panel = panel.child(muted(tr("ui.cockpit.no_checkpoints")));
    }
    for checkpoint in &exec.checkpoints {
        let id = checkpoint.id.clone();
        let label = viewmodel::checkpoint_label(&checkpoint.label);
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_2()
                .pr_1()
                .py_1p5()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .font_weight(FontWeight::MEDIUM)
                                .child(viewmodel::checkpoint_label(&checkpoint.label)),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(viewmodel::format_age(checkpoint.minutes_ago)),
                        ),
                )
                .children((!older).then(|| {
                    icon_button(
                        SharedString::from(format!("goback-{}", checkpoint.id)),
                        AppIcon::Rollback,
                        tr("ui.cockpit.go_back_here"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        lifecycle::ask_rewind(this, id.clone(), label.clone(), cx)
                    }))
                })),
        );
    }
    panel
}

/// Where the agents work (worktree or repository), with a button to open the folder.
fn workdirs_section(exec: &ExecutionView, cx: &mut Context<Shell>) -> Option<Div> {
    if exec.workdirs.is_empty() {
        return None;
    }
    let mut section = div().flex().flex_col().gap_1().child(section_label_icon(
        AppIcon::Worktree,
        tr("ui.cockpit.workdir_title"),
    ));
    for (ix, dir) in exec.workdirs.iter().enumerate() {
        let open = dir.clone();
        section = section.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(with_tooltip(
                    div()
                        .id(("workdir", ix))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::MONO)
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(dir.clone()),
                    dir.clone().into(),
                ))
                .child(
                    icon_button(
                        ("open-workdir", ix),
                        AppIcon::FolderOpen,
                        tr("ui.cockpit.workdir_open"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        lifecycle::open_result(this, crate::editor::open_folder(&open));
                        cx.notify();
                    })),
                ),
        );
    }
    Some(section)
}
