//! Task cockpit (Main.dc.html): task list, step timeline, agent lanes, tabs Log / Diff /
//! Artifacts / Scratchpad, message bar, checkpoints, artifacts and the "next decision" callout.

use std::time::Duration;

use gpui_kit::base::SelectableText;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{ExecutionId, RequestId, StepState, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::layout::{self, Breakpoint};
use crate::screens::conversation::{self, Composer};
use crate::screens::inbox;
use crate::screens::launch::LaunchDialog;
use crate::screens::lifecycle::{self, LifecycleState};
use crate::screens::workstreams;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, LogRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// The description of the task, in Markdown, with its pasted images.
    Description,
    /// The activity summary: a few facts per step (the default tab).
    Activity,
    /// The raw log, filtered.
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
    /// What the raw log shows, and the indexes of the lines it keeps.
    pub(crate) log_filter: viewmodel::LogFilter,
    log_search: Entity<InputState>,
    visible: Vec<usize>,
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
    /// The recipient menu of the message bar is open.
    target_menu: bool,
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
        let log_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.calm.log.search")));
        cx.subscribe_in(
            &log_search,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            selected: None,
            exec: None,
            tab: Tab::Activity,
            entries: vec![],
            rows: vec![],
            log_filter: viewmodel::LogFilter::default(),
            log_search,
            visible: vec![],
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
            target_menu: false,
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
        fresh.log_filter = viewmodel::LogFilter {
            search: String::new(),
            ..self.log_filter.clone()
        };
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
            self.target_menu = false;
            self.chat_agent = None;
            if self.tab == Tab::Chat {
                self.tab = Tab::Activity;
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
    pub(crate) fn open_chat(&mut self, agent: &str, store: &mut Store) {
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
            viewmodel::TaskGroup::WaitingForYou => cards.len().to_string(),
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
        let title = match group {
            viewmodel::TaskGroup::WaitingForYou => tr("ui.home.group.your_turn"),
            _ => tr(group.title_key()),
        };
        let mut heading = div().mt_2().flex().items_center().gap_2().child(
            div()
                .flex_1()
                .child(section_label(format!("{title} · {count}"))),
        );
        if group == viewmodel::TaskGroup::Attention {
            let refs: Vec<&TaskCard> = cards.iter().collect();
            heading = heading.children(lifecycle::resume_all_button("tasks-resume-all", &refs, cx));
        }
        list = list.child(heading);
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
                        )
                        // A workstream's task: "fait partie de <tâche mère>".
                        .children(viewmodel::part_of_text(&card).map(|text| {
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(icon_colored(AppIcon::Link, ICON_SMALL, theme::TEXT_SUBTLE))
                                .child(div().min_w_0().truncate().child(text))
                        })),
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
        // Never started: its whole sheet, with "Launch" (a workstream says its parent).
        return div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .children(workstreams::parent_link(&card, cx))
            .child(not_started_sheet(shell, &card, window, cx))
            .into_any_element();
    };

    let older = shell.cockpit.life.viewing.is_some();
    let breakpoint = Breakpoint::of(window);
    let compact = breakpoint == Breakpoint::Compact;
    let panel_width = layout::side_panel(window);
    // The step rail never takes more than ~45% of the work area: the log stays the largest
    // block whatever the number of steps.
    // What waits for the human on this run, on top: the decision card with its buttons, the
    // same as in the inbox.
    // The decisions of its workstreams sit here too, under the parent.
    let waiting: Vec<Decision> = if older {
        vec![]
    } else {
        shell
            .store
            .inbox
            .iter()
            .filter(|d| {
                d.execution == exec.id
                    || d.link
                        .as_ref()
                        .is_some_and(|l| l.parent.found && l.parent.task == card.id)
            })
            .cloned()
            .collect()
    };
    let rail_share = if waiting.is_empty() { 0.45 } else { 0.25 };
    let rail_max = ((layout::viewport_height(window) - 150.) * rail_share).max(120.);
    let strip = workstreams::strip(shell, &card, cx);
    // A workstream pill chosen: its detail in place of the parent's work area, under the
    // decisions of that workstream only.
    if let Some(child) = shell.workstreams.shown(&card.id).cloned() {
        let mine: Vec<Decision> = waiting.into_iter().filter(|d| d.task == child).collect();
        // A lower band, so the workstream's detail starts above the fold.
        // A launch approval has no detail below it, so its buttons must stay in view.
        let share = if mine
            .iter()
            .any(|d| matches!(d.body, DecisionBody::LaunchApproval { .. }))
        {
            0.6
        } else {
            0.3
        };
        let band_max = px(layout::viewport_height(window) * share);
        let decisions =
            decision_cards(shell, &mine, breakpoint, window, cx).map(|d| d.max_h(band_max));
        let has_chat = false;
        let detail = workstreams::detail(
            shell,
            &card,
            &child,
            step_row,
            move |row, ix, cx| agent_row(row, ix, has_chat, cx),
            cx,
        );
        return div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .children(workstreams::parent_link(&card, cx))
            .child(header(shell, &card, &exec, compact, cx))
            .children(strip)
            .children(lifecycle::error_line(shell, cx))
            .children(decisions)
            .child(detail)
            .children(lifecycle::toast(shell, cx))
            .into_any_element();
    }
    let decisions = decision_cards(shell, &waiting, breakpoint, window, cx);
    let mut work = div().relative().flex_1().min_h_0().flex().child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(lanes_and_steps(
                shell,
                &exec,
                rail_max,
                waiting.len(),
                breakpoint,
                cx,
            ))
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
        .children(workstreams::parent_link(&card, cx))
        .child(header(shell, &card, &exec, compact, cx))
        .children(strip)
        .children(older.then(|| lifecycle::older_banner(cx)))
        .children(lifecycle::error_line(shell, cx))
        .children(lifecycle::reason_panel(shell, &exec, cx))
        .children(decisions)
        .child(work)
        .children(lifecycle::toast(shell, cx))
        .into_any_element()
}

/// The decisions of the run, each as its inbox card, in a band above the work area. It
/// scrolls past half the window so the log stays visible.
fn decision_cards(
    shell: &mut Shell,
    waiting: &[Decision],
    breakpoint: Breakpoint,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if waiting.is_empty() {
        return None;
    }
    let band = div()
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
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(section_label_icon(
                    AppIcon::HumanGate,
                    tr("ui.cockpit.your_decision"),
                )))
                .children(other_decisions(shell, waiting, cx)),
        );
    // Wide windows: the cards sit side by side instead of a narrow column.
    let wide = breakpoint == Breakpoint::Wide && waiting.len() > 1;
    let mut cards = div().flex().gap_3();
    cards = if wide {
        cards.flex_wrap()
    } else {
        cards.flex_col()
    };
    for decision in waiting {
        let slot = if wide {
            div().flex_1().min_w(px(560.)).max_w(px(960.))
        } else {
            div().max_w(px(960.))
        };
        cards = cards.child(slot.child(inbox::decision_card(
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
    Some(band.child(cards))
}

/// The way to the decisions of the other tasks, beside the band: "Autres décisions · 3".
fn other_decisions(
    shell: &Shell,
    waiting: &[Decision],
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let others = shell.store.inbox.len().saturating_sub(waiting.len());
    if others == 0 {
        return None;
    }
    Some(
        button_with_icon(
            "other-decisions",
            AppIcon::Inbox,
            trf("ui.calm.other_decisions", &[("n", others.to_string())]),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| this.go(Route::Inbox, window, cx))),
    )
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
        .children(workstreams::add_button(card, cx))
        .child(actions)
        .children(toggle)
        .children(harness_notice(exec).map(|n| div().w_full().child(n)))
}

/// A calm line when a harness the agents of this run use is not installed.
fn harness_notice(exec: &ExecutionView) -> Option<Div> {
    let mut used: Vec<&str> = exec
        .step_agents
        .values()
        .flatten()
        .map(|a| a.harness.as_str())
        .chain(
            exec.lanes
                .iter()
                .map(|l| l.harness.split(" · ").next().unwrap_or(l.harness.as_str())),
        )
        .collect();
    used.sort_unstable();
    used.dedup();
    crate::screens::onboarding::harness_notice(&used)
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

/// The steps of a compact window: one horizontal strip, so the work area keeps its height.
fn steps_strip(shell: &mut Shell, exec: &ExecutionView) -> Stateful<Div> {
    let mut strip = div()
        .id("steps-strip")
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_5()
        .py_2()
        .overflow_x_scroll()
        .track_scroll(&shell.cockpit.steps_scroll)
        .border_b_1()
        .border_color(c(theme::BORDER));
    for (ix, step) in exec.steps.iter().enumerate() {
        let look = step_look(step);
        let current = matches!(look, StepLook::Live | StepLook::Yours | StepLook::Failed);
        let (color, weight) = match look {
            StepLook::Live | StepLook::Yours => (theme::TEXT, FontWeight::SEMIBOLD),
            StepLook::Failed => (theme::DANGER, FontWeight::MEDIUM),
            StepLook::Done => (theme::TEXT_STRONG_MUTED, FontWeight::NORMAL),
            StepLook::Upcoming => (theme::TEXT_SUBTLE, FontWeight::NORMAL),
        };
        if ix > 0 {
            strip = strip.child(
                div()
                    .flex_none()
                    .w(px(12.))
                    .h(px(1.))
                    .bg(c(theme::BORDER_STRONG)),
            );
        }
        let mut item = div()
            .id(("strip-step", ix))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .px_1p5()
            .py(px(3.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .child(step_marker(look, step, ix + 1))
            .child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(weight)
                    .text_color(c(color))
                    .child(step.id.to_string()),
            );
        item = match look {
            StepLook::Live => item
                .bg(c(theme::RUNNING_BG))
                .border_color(c(theme::RUNNING)),
            StepLook::Yours => item.bg(theme::accent_soft()).border_color(c(theme::ACCENT)),
            _ => item,
        };
        let mut tip = vec![viewmodel::step_meta(step)];
        if current {
            tip.extend(viewmodel::step_started_text(step, jiff::Timestamp::now()));
        }
        if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
            let (main, calls) = viewmodel::step_agents_text(agents);
            tip.extend(main);
            tip.extend(calls);
        }
        strip = strip.child(with_tooltip(item, tip.join("\n").into()));
    }
    if std::mem::take(&mut shell.cockpit.reveal_step) && !exec.steps.is_empty() {
        // Children alternate step / connector.
        let current = exec.current_step.min(exec.steps.len() - 1);
        shell.cockpit.steps_scroll.scroll_to_item(current * 2);
    }
    strip
}

/// One agent on one line: name and harness, what it does, the file it last touched, when it
/// last did something. A click opens its conversation.
fn agent_row(
    row: &viewmodel::AgentRow,
    ix: usize,
    has_chat: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let agent = row.name.clone();
    let mut line = div()
        .id(("agent-row", ix))
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_2()
        .py(px(5.))
        .rounded(theme::radius_small())
        .text_size(px(theme::TEXT_META))
        .child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(c(if row.finished {
                    theme::TEXT_SUBTLE
                } else {
                    theme::RUNNING
                })),
        )
        .child(
            div()
                .w(px(150.))
                .flex_none()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap_1p5()
                .child(
                    div()
                        .truncate()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(theme::TEXT))
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(row.harness.clone()),
                ),
        )
        .child(
            div()
                .w(px(130.))
                .flex_none()
                .truncate()
                .text_color(c(row.state.1))
                .child(row.state.0.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme::MONO)
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(row.file.clone().unwrap_or_default()),
        );
    if let Some(activity) = &row.activity {
        let mut when = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .children(
                activity
                    .idle
                    .then(|| icon_colored(AppIcon::Quiet, 12., theme::TEXT)),
            )
            .child(activity.text.clone());
        when = if activity.idle {
            when.text_color(c(theme::TEXT))
                .font_weight(FontWeight::SEMIBOLD)
        } else {
            when.text_color(c(theme::TEXT_SUBTLE))
        };
        line = line.child(when);
    }
    let tip = match &row.activity {
        Some(activity) if has_chat => format!(
            "{}\n{}",
            activity.tip,
            trf("ui.icons.open_chat_with", &[("agent", row.name.clone())])
        ),
        Some(activity) => activity.tip.clone(),
        None => row.name.clone(),
    };
    if has_chat {
        line = focusable(line)
            .cursor_pointer()
            .role(Role::Button)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cockpit.open_chat(&agent, &mut this.store);
                cx.notify();
            }));
    }
    with_tooltip(line, tip.into())
}

fn lanes_and_steps(
    shell: &mut Shell,
    exec: &ExecutionView,
    max_height: f32,
    decisions: usize,
    breakpoint: Breakpoint,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let now = jiff::Timestamp::now();
    // Agents: one row each. When none works, one line says why (or nothing once it ended).
    let rows = viewmodel::agent_rows(exec, &shell.cockpit.entries, now);
    let idle = viewmodel::idle_reason(exec, decisions);
    let mut agents = div()
        .id("lanes")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .overflow_y_scroll();
    let show_agents = !rows.is_empty() || idle.is_some();
    if show_agents {
        agents = agents.child(div().pb_1().child(section_label(tr("ui.cockpit.lanes"))));
    }
    if let Some(idle) = idle {
        agents = agents.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(icon_colored(AppIcon::Info, ICON_SMALL, theme::TEXT_SUBTLE))
                .child(idle),
        );
    }
    // Agents waiting for a slot outside a known step.
    for queued in exec.queue.iter().filter(|q| q.step.is_none()) {
        agents = agents.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::LINK))
                .child(viewmodel::queue_text(queued)),
        );
    }
    for (ix, row) in rows.iter().enumerate() {
        let has_chat = shell.cockpit.sessions.iter().any(|s| s.agent == row.name);
        agents = agents.child(agent_row(row, ix, has_chat, cx));
    }

    if breakpoint == Breakpoint::Compact {
        let strip = steps_strip(shell, exec);
        let mut column = div().flex().flex_col().flex_none().child(strip);
        if show_agents {
            column = column.child(
                div()
                    .flex()
                    .flex_none()
                    .max_h(px(max_height))
                    .px_5()
                    .py_2()
                    .border_b_1()
                    .border_color(c(theme::BORDER))
                    .child(agents),
            );
        }
        return column.into_any_element();
    }

    // Step timeline, with its own scroll: the current step is brought into view.
    let mut steps = div()
        .id("steps")
        .flex()
        .flex_col()
        .gap(px(2.))
        .w(px(if breakpoint == Breakpoint::Wide {
            320.
        } else {
            250.
        }))
        .flex_none()
        .overflow_y_scroll()
        .track_scroll(&shell.cockpit.steps_scroll);
    steps = steps.child(div().pb_1().child(section_label(tr("ui.cockpit.steps"))));
    for (ix, step) in exec.steps.iter().enumerate() {
        steps = steps.child(step_row(exec, ix, step, now));
    }
    if std::mem::take(&mut shell.cockpit.reveal_step) && !exec.steps.is_empty() {
        // Child 0 is the heading.
        let current = exec.current_step.min(exec.steps.len() - 1);
        shell.cockpit.steps_scroll.scroll_to_item(current + 1);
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
        .children(show_agents.then_some(agents))
        .into_any_element()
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
    // Description first: what the task is about, then what it did. A dot marks a draft.
    let dirty = super::description::is_dirty(shell, &exec.task, cx);
    let mut description_tab = self::tab(
        "tab-description",
        tr("ui.cockpit.tab.description"),
        current == Tab::Description,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.cockpit.tab = Tab::Description;
        cx.notify();
    }));
    if dirty {
        description_tab = description_tab
            .aria_label(tr("ui.description.tab_unsaved"))
            .child(div().ml_1p5().child(super::description::unsaved_dot()));
    }
    let mut tabs = div()
        .flex()
        .flex_none()
        .px_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(description_tab)
        .child(tab_button(
            Tab::Activity,
            "tab-activity",
            "ui.calm.tab.activity",
            cx,
        ))
        .child(tab_button(Tab::Log, "tab-log", "ui.calm.tab.raw_log", cx))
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
        Tab::Description => match shell.store.task(&exec.task).cloned() {
            Some(card) => super::description::panel(shell, &card, false, window, cx),
            None => div().into_any_element(),
        },
        Tab::Activity => activity_tab(shell, exec, cx).into_any_element(),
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
        // Writing to the agents has no place beside the task's own text.
        .children((current != Tab::Description).then(|| message_bar(shell, exec, window, cx)))
}

/// The activity summary: a few facts per step, newest step first, and the step's past
/// conversations.
fn activity_tab(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let summary = viewmodel::activity_summary(&shell.cockpit.entries, &exec.steps);
    let mut column = div()
        .id("activity")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_4()
        .px_5()
        .py_4()
        .overflow_y_scroll();
    // The workstreams first: questions settled by the supervisor, progress notes.
    let card = shell.store.task(&exec.task).cloned();
    if let Some(entries) = card.and_then(|card| workstreams::activity(shell, &card, cx)) {
        column = column.child(entries);
    } else if summary.is_empty() {
        return column.child(muted(tr("ui.calm.activity.empty")));
    }
    for (group_ix, group) in summary.iter().enumerate() {
        let state = exec
            .steps
            .iter()
            .find(|s| s.id.as_str() == group.step)
            .map(viewmodel::step_meta);
        let mut block = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_size(px(theme::TEXT_BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::TEXT))
                        .child(group.step.clone()),
                )
                .children(state.map(|s| {
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(s)
                })),
        );
        for fact in &group.facts {
            let color = if fact.is_problem() {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            };
            block = block.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(if fact.is_problem() {
                        theme::DANGER
                    } else {
                        theme::TEXT
                    }))
                    .child(icon_colored(fact.icon(), ICON_SMALL, color))
                    .child(fact.text()),
            );
        }
        // The conversations of this step, finished ones included.
        let sessions: Vec<AgentSession> = shell
            .cockpit
            .sessions
            .iter()
            .filter(|s| s.step == group.step)
            .cloned()
            .collect();
        if !sessions.is_empty() {
            let mut links = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .pt_1()
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr("ui.calm.activity.conversations")),
                );
            for (ix, session) in sessions.into_iter().enumerate() {
                let agent = session.agent.clone();
                links = links.child(
                    button_with_icon(
                        SharedString::from(format!("activity-chat-{group_ix}-{ix}")),
                        AppIcon::Chat,
                        session.agent.clone(),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cockpit.open_chat(&agent, &mut this.store);
                        cx.notify();
                    })),
                );
            }
            block = block.child(links);
        }
        column = column.child(block);
    }
    column
}

fn log_tab(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let search = shell.cockpit.log_search.read(cx).value().to_string();
    shell.cockpit.log_filter.search = search;
    shell.cockpit.visible =
        viewmodel::filter_log(&shell.cockpit.entries, &shell.cockpit.log_filter);
    let state = &shell.cockpit;
    let count = state.visible.len();
    if state.follow {
        state.log_scroll.scroll_to_bottom();
    }
    let view = cx.entity();
    let list = uniform_list("log-rows", count, move |range, _, cx| {
        let cockpit = &view.read(cx).cockpit;
        range
            .filter_map(|ix| {
                cockpit
                    .visible
                    .get(ix)
                    .and_then(|&row| cockpit.rows.get(row))
                    .map(|row| log_row_element(ix, row))
            })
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
    let filter = state.log_filter.clone();
    let total = state.entries.len();
    let lines = if count == total {
        trn("ui.log.lines", count)
    } else {
        trf(
            "ui.calm.log.shown",
            &[("n", count.to_string()), ("total", total.to_string())],
        )
    };
    let chip = |id: &'static str, key: &'static str, on: bool| choice(id, tr(key), on);
    let filters = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .child(
            chip("log-writes", "ui.calm.log.writes", filter.writes).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.writes = !this.cockpit.log_filter.writes;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-commands", "ui.calm.log.commands", filter.commands).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.commands = !this.cockpit.log_filter.commands;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-errors", "ui.calm.log.errors", filter.errors).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.errors = !this.cockpit.log_filter.errors;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-reads", "ui.calm.log.show_reads", filter.show_reads).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.show_reads = !this.cockpit.log_filter.show_reads;
                    cx.notify();
                },
            )),
        );
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .child(filters)
                .child(
                    div()
                        .w(px(220.))
                        .child(Input::new(&shell.cockpit.log_search).prefix(icon_colored(
                            AppIcon::Search,
                            ICON_SMALL,
                            theme::TEXT_SUBTLE,
                        ))),
                )
                .child(muted(lines))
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
    let mut highlights = vec![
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
    if !row.agent.is_empty() {
        highlights.push((
            row.agent.clone(),
            HighlightStyle {
                color: Some(c(theme::TEXT_STRONG_MUTED)),
                ..Default::default()
            },
        ));
    }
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
    // Only live agents can read a message.
    let live: Vec<(usize, String)> = shell
        .cockpit
        .sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.live.is_some())
        .map(|(ix, s)| (ix, s.agent.clone()))
        .collect();
    if live.is_empty() {
        // Nobody reads now: say so, instead of a field that cannot send.
        return div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon_colored(AppIcon::Chat, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(tr("ui.calm.message.nobody"))
            .into_any_element();
    }
    // The target is always a live agent.
    if !live.iter().any(|(ix, _)| *ix == shell.cockpit.target) {
        shell.cockpit.target = live[0].0;
    }
    let state = &shell.cockpit;
    let session = state.target_session();
    let agent = session.map(|s| s.agent.clone()).unwrap_or_default();
    let hint = session.and_then(|s| {
        viewmodel::message_hint(s.live.as_ref(), false, !state.message.images.is_empty())
    });
    let several = live.len() > 1;
    let mut target = div()
        .id("message-target")
        .flex()
        .items_center()
        .gap_1()
        .px(px(10.))
        .h(px(28.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .text_size(px(theme::TEXT_SECONDARY))
        .font_weight(FontWeight::MEDIUM)
        .child(trf("ui.cockpit.message.to", &[("agent", agent)]));
    if several {
        target = focusable(target)
            .cursor_pointer()
            .role(Role::Button)
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.target_menu = !this.cockpit.target_menu;
                cx.notify();
            }));
    }
    let mut head = div()
        .relative()
        .flex()
        .flex_none()
        .px_4()
        .pt_3()
        .child(target);
    if several && state.target_menu {
        let current = state.target;
        let mut menu = div()
            .absolute()
            .bottom(px(32.))
            .left(px(16.))
            .w(px(220.))
            .p_1()
            .flex()
            .flex_col()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .rounded(theme::radius_menu())
            .shadow_lg();
        for (ix, name) in live {
            let selected = ix == current;
            let mut row = focusable(
                div()
                    .id(("message-target-item", ix))
                    .px_2()
                    .py(px(6.))
                    .rounded(theme::radius_small())
                    .text_size(px(theme::TEXT_SECONDARY))
                    .cursor_pointer()
                    .role(Role::MenuItem)
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(name),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cockpit.target = ix;
                this.cockpit.target_menu = false;
                cx.notify();
            }));
            if selected {
                row = row
                    .bg(c(theme::SURFACE_MUTED))
                    .font_weight(FontWeight::SEMIBOLD);
            }
            menu = menu.child(row);
        }
        head = head.child(menu);
    }
    div()
        .flex()
        .flex_none()
        .flex_col()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(head)
        .child(conversation::render(
            &state.message,
            "cockpit-message",
            composer,
            send_message,
            hint,
            cx,
        ))
        .into_any_element()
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
    panel = panel.child(section_label(tr("ui.cockpit.checkpoints")));
    if exec.checkpoints.is_empty() {
        panel = panel.child(muted(tr("ui.cockpit.no_checkpoints")));
    }
    for checkpoint in &exec.checkpoints {
        let id = checkpoint.id.clone();
        let label = viewmodel::checkpoint_label(&checkpoint.label);
        let (steps, files) =
            viewmodel::rewind_cost(&checkpoint.label, &exec.steps, &shell.cockpit.entries);
        let cost = viewmodel::rewind_text(steps, files);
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
                                .child(viewmodel::join_meta([
                                    viewmodel::format_age(checkpoint.minutes_ago),
                                    viewmodel::rewind_undoes(steps, files).unwrap_or_default(),
                                ])),
                        ),
                )
                .children((!older).then(|| {
                    icon_button(
                        SharedString::from(format!("goback-{}", checkpoint.id)),
                        AppIcon::Rollback,
                        cost.clone(),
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

/// A task never started: its whole sheet (description, success criteria, orchestration,
/// repositories, what it waits for), with "Launch" and "Edit".
fn not_started_sheet(
    shell: &mut Shell,
    card: &TaskCard,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    // The description is written before the first launch: it is what the agents read.
    let description = super::description::panel(shell, card, true, window, cx);
    let shell: &Shell = shell;
    let launch_task = card.id.clone();
    let edit_task = card.id.clone();
    let label = |key: &str| {
        div()
            .text_size(px(theme::TEXT_META))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::TEXT_SUBTLE))
            .child(tr(key))
    };
    let info = shell.cockpit.life.info.as_ref();
    let mut sheet = crate::components::card()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(820.))
        .p_6();
    // Title, project, actions.
    sheet = sheet.child(
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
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
                            .child(viewmodel::join_meta([
                                card.project_label(),
                                tr("ui.cockpit.not_started").to_string(),
                            ])),
                    ),
            )
            .child(
                icon_button(
                    "edit-todo",
                    AppIcon::Edit,
                    tr("ui.cockpit.edit"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    crate::screens::new_task::open_edit(this, &edit_task, window, cx)
                })),
            )
            .child(
                button_with_icon(
                    "launch-todo",
                    AppIcon::Play,
                    tr("ui.cockpit.launch"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    // A workstream whose launch waits for approval: "Launch" approves it.
                    let request = this.store.inbox.iter().find(|d| {
                        d.task == launch_task
                            && matches!(d.body, DecisionBody::LaunchApproval { .. })
                    });
                    this.launch = Some(match request {
                        Some(decision) => LaunchDialog::for_approval(decision, &this.store),
                        None => LaunchDialog::for_task(&launch_task, &this.store),
                    });
                    cx.notify();
                })),
            ),
    );
    // What it waits for, first: it decides when it can start.
    if let Some(dependency) = &card.depends_on_title {
        let blocked = card.badges.iter().any(|b| matches!(b, Badge::BlockedBy(_)));
        let key = if blocked {
            "ui.calm.sheet.blocked_by"
        } else {
            "ui.calm.sheet.after"
        };
        sheet = sheet.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_MUTED))
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(icon_colored(
                    if blocked {
                        AppIcon::StateWaitingSlot
                    } else {
                        AppIcon::CircleCheck
                    },
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(trf(key, &[("task", dependency.clone())])),
        );
    }
    // Description (written and previewed in place) and success criteria.
    sheet = sheet.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label("ui.lifecycle.task.title"))
            .child(description),
    );
    if let Some(info) = info.filter(|i| !i.criteria.is_empty()) {
        let mut criteria = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(label("ui.lifecycle.task.criteria"));
        for criterion in &info.criteria {
            criteria = criteria.child(
                div()
                    .flex()
                    .gap_1p5()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(bullet())
                    .child(div().flex_1().min_w_0().child(criterion.clone())),
            );
        }
        sheet = sheet.child(criteria);
    }
    // How it will run.
    let orchestration = if card.orchestration.is_empty() {
        tr("ui.calm.sheet.orchestration_at_launch").to_string()
    } else {
        card.orchestration.clone()
    };
    let repos = shell
        .store
        .projects
        .iter()
        .find(|p| p.id == card.project)
        .map(|p| p.repos.join(", "))
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| tr("ui.calm.sheet.no_repos").to_string());
    let fact = |key: &str, value: String| {
        div()
            .flex()
            .flex_col()
            .gap_0p5()
            .min_w(px(200.))
            .flex_1()
            .child(label(key))
            .child(
                div()
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(value),
            )
    };
    sheet = sheet.child(
        div()
            .flex()
            .flex_wrap()
            .gap_4()
            .child(fact("ui.calm.sheet.orchestration", orchestration))
            .child(fact("ui.calm.sheet.repos", repos)),
    );
    if let Some(ticket) = info.and_then(|i| i.ticket.clone()) {
        sheet = sheet.child(fact("ui.calm.sheet.ticket", ticket));
    }
    div()
        .id("not-started")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .px_6()
        .py_8()
        .child(sheet)
        .into_any_element()
}
