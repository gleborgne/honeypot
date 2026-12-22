//! The page of a task never started: its name, what to do, its files, its projects, then the
//! rarer options folded under them. What is typed is saved on its own, a moment after the last
//! key. The name and the criteria are edited the same way on a started task ([`details`]).

use std::collections::HashSet;
use std::time::Duration;

use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ExecutionStatus, ProjectId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::delete_task;
use crate::screens::description::{self, Incoming};
use crate::screens::pickers::{self, Menu, Place};
use honeypot_client::board::{BoardTask, TaskChange};
use honeypot_client::description::is_dirty;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// Pause in the typing before it is saved.
const SAVE_AFTER: Duration = Duration::from_millis(700);
/// Tasks shown under the search of "wait for another task".
const DEPENDS_SHOWN: usize = 6;

/// What the page edits.
#[derive(Debug, Clone, Default)]
struct Fields {
    title: String,
    description: String,
    criteria: Vec<String>,
}

impl PartialEq for Fields {
    /// Line endings and blank ends do not count.
    fn eq(&self, other: &Self) -> bool {
        self.title.trim() == other.title.trim()
            && !is_dirty(&self.description, &other.description)
            && self.criteria == other.criteria
    }
}

impl Fields {
    fn of(task: &BoardTask) -> Self {
        Self {
            title: task.title.clone(),
            description: task.description.clone(),
            criteria: task.success_criteria.clone(),
        }
    }

    /// What to send to go from `self` to `typed`. An empty name is never sent: a task has one.
    fn change_to(&self, typed: &Self) -> Option<TaskChange> {
        let title = typed.title.trim();
        let change = TaskChange {
            title: (!title.is_empty() && title != self.title.trim()).then(|| title.to_owned()),
            description: is_dirty(&self.description, &typed.description)
                .then(|| typed.description.clone()),
            criteria: (self.criteria != typed.criteria).then(|| typed.criteria.clone()),
        };
        (change.title.is_some() || change.description.is_some() || change.criteria.is_some())
            .then_some(change)
    }
}

/// The task changed elsewhere, and nothing typed here would be lost by showing it. The board
/// lags behind a save: the text it had before (`seen`) is no news.
fn is_news(board: &Fields, seen: &Fields, saved: &Fields, typed: &Fields) -> bool {
    board != seen && board != saved && typed == saved
}

pub struct PrepareState {
    task: Option<TaskId>,
    title: Entity<InputState>,
    text: Entity<TextareaState>,
    criteria: Entity<TextareaState>,
    /// What the service has.
    saved: Fields,
    /// The board's copy at the last look.
    seen: Fields,
    /// Counts the edits: only the timer of the last one saves.
    edits: u64,
    saving: bool,
    /// The last save was refused.
    failed: bool,
    /// The launch is on its way.
    starting: bool,
    launcher: Option<String>,
    mode: WorkMode,
    /// Repos left out of the run.
    without: HashSet<String>,
    options_open: bool,
    when: Entity<InputState>,
    dep_search: Entity<InputState>,
    notice: Option<&'static str>,
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

impl PrepareState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let title =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.prepare.title_hint")));
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(7, 22)
                .placeholder(tr("ui.new.placeholder"))
        });
        let criteria = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 10)
                .placeholder(tr("ui.new_task.criteria_placeholder"))
        });
        let when = cx
            .new(|cx| InputState::new(window, cx).placeholder(tr("ui.new_task.when_placeholder")));
        let dep_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.new_task.depends_search")));
        cx.subscribe_in(&title, window, Self::typed).detach();
        cx.subscribe_in(&text, window, Self::typed_area).detach();
        cx.subscribe_in(&criteria, window, Self::typed_area)
            .detach();
        cx.subscribe_in(
            &dep_search,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            task: None,
            title,
            text,
            criteria,
            saved: Fields::default(),
            seen: Fields::default(),
            edits: 0,
            saving: false,
            failed: false,
            starting: false,
            launcher: None,
            mode: WorkMode::Worktree,
            without: HashSet::new(),
            options_open: false,
            when,
            dep_search,
            notice: None,
        }
    }

    fn typed(
        shell: &mut Shell,
        _: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        edited(shell, event, window, cx);
    }

    fn typed_area(
        shell: &mut Shell,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        edited(shell, event, window, cx);
    }

    fn fields(&self, cx: &App) -> Fields {
        Fields {
            title: self.title.read(cx).value().to_string(),
            description: self.text.read(cx).value().to_string(),
            criteria: lines(&self.criteria.read(cx).value()),
        }
    }

    /// The task is gone: nothing of it is saved any more.
    pub fn forget(&mut self, task: &TaskId) {
        if self.task.as_ref() == Some(task) {
            self.task = None;
        }
    }
}

/// Saves a moment after the last key.
fn edited(shell: &mut Shell, event: &InputEvent, window: &mut Window, cx: &mut Context<Shell>) {
    if !matches!(event, InputEvent::Change) {
        return;
    }
    let st = &mut shell.prepare;
    if st.fields(cx) == st.saved {
        return;
    }
    st.edits += 1;
    let edit = st.edits;
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SAVE_AFTER).await;
        let _ = this.update_in(cx, |shell, window, cx| {
            if shell.prepare.edits == edit {
                save(shell, window, cx);
            }
        });
    })
    .detach();
}

/// Sends what changed since the last save.
fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.prepare;
    let Some(task) = st.task.clone().filter(|_| !st.saving) else {
        return;
    };
    let typed = st.fields(cx);
    let Some(change) = st.saved.change_to(&typed) else {
        return;
    };
    st.saving = true;
    let sent = task.clone();
    description::spawn(
        shell,
        window,
        cx,
        move |client| client.change_task(&sent, change),
        move |shell, result, window, cx| {
            let refused = result.err();
            if let Some(error) = &refused {
                shell.store.error = Some(error.to_string());
            }
            let st = &mut shell.prepare;
            if st.task.as_ref() != Some(&task) {
                return;
            }
            st.saving = false;
            st.failed = refused.is_some();
            if refused.is_none() {
                // An empty name was not sent: the old one stays.
                st.saved = Fields {
                    title: if typed.title.trim().is_empty() {
                        st.saved.title.clone()
                    } else {
                        typed.title.clone()
                    },
                    ..typed
                };
                // Typed while this one was on its way.
                save(shell, window, cx);
            }
        },
    );
    cx.notify();
}

/// Points the inputs at `task`, and follows its changes made elsewhere.
fn sync(shell: &mut Shell, task: &BoardTask, window: &mut Window, cx: &mut Context<Shell>) {
    let board = Fields::of(task);
    let same = shell.prepare.task.as_ref() == Some(&task.id);
    if !same {
        // The last keys of the previous task.
        let st = &mut shell.prepare;
        if let Some(previous) = st.task.take()
            && let Some(change) = st.saved.change_to(&st.fields(cx))
        {
            description::spawn(
                shell,
                window,
                cx,
                move |client| client.change_task(&previous, change),
                |shell, result, _, _| {
                    if let Err(error) = result {
                        shell.store.error = Some(error.to_string());
                    }
                },
            );
        }
        let st = &mut shell.prepare;
        st.task = Some(task.id.clone());
        st.saving = false;
        st.failed = false;
        st.starting = false;
        st.launcher = None;
        st.mode = WorkMode::Worktree;
        st.without.clear();
        st.options_open = false;
        st.notice = None;
        for input in [&st.when, &st.dep_search] {
            input.update(cx, |i, cx| i.set_value("", window, cx));
        }
    }
    let st = &mut shell.prepare;
    if !same || is_news(&board, &st.seen, &st.saved, &st.fields(cx)) {
        st.saved = board.clone();
        st.title
            .update(cx, |i, cx| i.set_value(board.title.clone(), window, cx));
        st.text.update(cx, |i, cx| {
            i.set_value(board.description.clone(), window, cx)
        });
        st.criteria.update(cx, |i, cx| {
            i.set_value(board.criteria.join("\n"), window, cx)
        });
    }
    st.seen = board;
}

// ---------------------------------------------------------------- actions

fn receive(shell: &mut Shell, files: Vec<Incoming>, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(task) = shell.prepare.task.clone() {
        description::attach(shell, &task, files, false, window, cx);
    }
}

fn set_projects(
    shell: &mut Shell,
    projects: Vec<ProjectId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.prepare.notice = None;
    if let Some(task) = shell.prepare.task.clone() {
        shell.call(
            window,
            cx,
            move |client| client.link_projects(&task, projects),
            |_, (), _, _| {},
        );
    }
}

fn pick(shell: &mut Shell, id: String, _: &mut Window, _: &mut Context<Shell>) {
    crate::prefs::set_last_recipe(&id);
    shell.prepare.launcher = Some(id);
}

/// Who does the work: the choice made here, else the one the task already names.
fn launcher(shell: &Shell, task: &BoardTask) -> Option<String> {
    let known = shell
        .store
        .task(&task.id)
        .map(|card| card.orchestration.clone());
    let wanted = shell.prepare.launcher.clone().or(known);
    pickers::chosen(&shell.store, &task.projects, wanted.as_deref())
}

fn repos(shell: &Shell, task: &BoardTask) -> Vec<String> {
    shell
        .store
        .projects
        .iter()
        .filter(|p| task.projects.contains(&p.id))
        .flat_map(|p| p.repos.iter().cloned())
        .collect()
}

/// What a launch needs, or `None` with the reason on the page.
fn options(shell: &mut Shell, task: &BoardTask) -> Option<LaunchOptions> {
    if task.projects.is_empty() {
        shell.prepare.notice = Some("ui.new.need_project");
        shell.open_menu = Some(Menu::Projects(Place::Prepare));
        return None;
    }
    let Some(orchestration) = launcher(shell, task) else {
        shell.prepare.notice = Some("ui.new.need_agent");
        return None;
    };
    let all = repos(shell, task);
    let st = &shell.prepare;
    let kept: Vec<String> = all
        .iter()
        .filter(|r| !st.without.contains(*r))
        .cloned()
        .collect();
    Some(LaunchOptions {
        orchestration,
        mode: st.mode,
        // None listed means all of them.
        repos: if kept.len() == all.len() {
            vec![]
        } else {
            kept
        },
    })
}

fn launch(shell: &mut Shell, task: &BoardTask, window: &mut Window, cx: &mut Context<Shell>) {
    cx.notify();
    if shell.prepare.starting {
        return;
    }
    let Some(options) = options(shell, task) else {
        return;
    };
    let st = &mut shell.prepare;
    st.starting = true;
    st.notice = None;
    // The last keys go first: the agents read them.
    st.edits += 1;
    let typed = st.fields(cx);
    let change = st.saved.change_to(&typed);
    shell.store.error = None;
    let (sent, id) = (task.id.clone(), task.id.clone());
    description::spawn(
        shell,
        window,
        cx,
        move |client| {
            if let Some(change) = change {
                client.change_task(&sent, change)?;
            }
            client.start_execution(&sent, options)
        },
        move |shell, result, window, cx| {
            shell.prepare.starting = false;
            match result {
                Ok(_) => {
                    if shell.prepare.task.as_ref() == Some(&id) {
                        shell.prepare.saved = typed;
                    }
                    shell.store.refresh();
                    if shell.cockpit.selected.as_ref() == Some(&id) {
                        shell.open_task(&id, window, cx);
                    }
                }
                Err(error) => shell.store.error = Some(error.to_string()),
            }
            cx.notify();
        },
    );
}

fn plan(shell: &mut Shell, task: &BoardTask, window: &mut Window, cx: &mut Context<Shell>) {
    cx.notify();
    let at = shell.prepare.when.read(cx).value().trim().to_owned();
    if at.is_empty() {
        return;
    }
    let Some(options) = options(shell, task) else {
        return;
    };
    let id = task.id.clone();
    shell.call(
        window,
        cx,
        move |client| client.schedule_task(&id, &at, options),
        |shell, (), window, cx| {
            let when = shell.prepare.when.clone();
            when.update(cx, |i, cx| i.set_value("", window, cx));
        },
    );
}

// ---------------------------------------------------------------- render

fn label(text: SharedString) -> Div {
    div()
        .text_size(px(theme::TEXT_BODY))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

fn block(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(label(tr(title)))
        .child(content)
}

/// "Saved", "saving…", "starts tomorrow at 9:00": the line at the top of the page.
fn status(shell: &Shell, task: &BoardTask) -> SharedString {
    let st = &shell.prepare;
    if st.starting {
        return tr("ui.prepare.starting");
    }
    if st.saving {
        return tr("ui.description.saving");
    }
    if st.failed {
        return tr("ui.prepare.not_saved");
    }
    match &task.scheduled {
        Some(planned) => trf(
            "ui.prepare.planned",
            &[("when", viewmodel::scheduled_when(planned.at))],
        ),
        None => tr("ui.prepare.saved"),
    }
}

fn top_bar(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let launcher = launcher(shell, task);
    let picker = pickers::launcher_picker(
        shell,
        Place::Prepare,
        &task.projects,
        launcher.as_deref(),
        pick,
        cx,
    );
    let go = tall(button_with_icon(
        "launch-todo",
        AppIcon::Play,
        tr("ui.cockpit.launch"),
        BtnKind::Primary,
    ));
    let go = if task.blocked || shell.prepare.starting {
        disabled(go)
    } else {
        let task = task.clone();
        go.on_click(cx.listener(move |this, _, window, cx| launch(this, &task, window, cx)))
    };
    let (id, title) = (task.id.clone(), task.title.clone());
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            square_button(
                "prepare-back",
                AppIcon::Back,
                vec![tr("ui.prepare.back")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Board, window, cx))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(status(shell, task)),
        )
        .child(
            square_button(
                "prepare-delete",
                AppIcon::Trash,
                vec![tr("ui.delete_task.button")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                delete_task::ask(this, &id, &title, window, cx)
            })),
        )
        .child(picker)
        .child(go)
}

/// "Waits for the end of Export CSV": why the launch button is off.
fn blocked(shell: &Shell, task: &BoardTask) -> Option<Div> {
    if !task.blocked {
        return None;
    }
    let names: Vec<String> = task
        .depends_on
        .iter()
        .filter_map(|id| shell.store.board_task(id))
        .filter(|t| t.status != Some(ExecutionStatus::Succeeded) && t.closed_at.is_none())
        .map(|t| t.title.clone())
        .collect();
    Some(note(
        AppIcon::StateWaitingSlot,
        trf("ui.calm.sheet.blocked_by", &[("task", names.join(", "))]),
    ))
}

fn note(mark: AppIcon, text: SharedString) -> Div {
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
        .child(icon(mark, ICON_SMALL))
        .child(div().flex_1().min_w_0().child(text))
}

fn planning(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let form_task = task.clone();
    let mut column = div().flex().flex_col().gap_2();
    if let Some(planned) = &task.scheduled {
        let id = task.id.clone();
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon(AppIcon::Schedule, ICON_SMALL))
                .child(div().px_1().child(viewmodel::scheduled_when(planned.at)))
                .child(
                    icon_button(
                        "prepare-unschedule",
                        AppIcon::Close,
                        tr("ui.prepare.unplan"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let id = id.clone();
                        this.call(
                            window,
                            cx,
                            move |client| client.unschedule_task(&id),
                            |_, (), _, _| {},
                        );
                    })),
                ),
        );
    }
    column.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .w(px(240.))
                    .child(Input::new(&shell.prepare.when).aria_label(tr("ui.prepare.plan"))),
            )
            .child(
                button("prepare-plan", tr("ui.prepare.plan_go"), BtnKind::Secondary).on_click(
                    cx.listener(move |this, _, window, cx| plan(this, &form_task, window, cx)),
                ),
            ),
    )
}

fn depends(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let mut column = div().flex().flex_col().gap_2();
    for on in &task.depends_on {
        let title = shell
            .store
            .board_task(on)
            .map_or_else(|| on.to_string(), |t| t.title.clone());
        let (id, on) = (task.id.clone(), on.clone());
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().min_w_0().truncate().child(title))
                .child(
                    icon_button(
                        SharedString::from(format!("dep-clear-{on}")),
                        AppIcon::Close,
                        tr("ui.new_task.depends_clear"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (id, on) = (id.clone(), on.clone());
                        this.call(
                            window,
                            cx,
                            move |client| client.remove_dependency(&id, &on),
                            |_, (), _, _| {},
                        );
                    })),
                ),
        );
    }
    let search = &shell.prepare.dep_search;
    let query = search.read(cx).value().trim().to_lowercase();
    column = column.child(
        div()
            .max_w(px(420.))
            .child(Input::new(search).prefix(icon_colored(
                AppIcon::Search,
                ICON,
                theme::TEXT_SUBTLE,
            ))),
    );
    // The whole list says nothing useful before a word is typed.
    if query.is_empty() {
        return column;
    }
    let found: Vec<&BoardTask> = shell
        .store
        .board
        .iter()
        .filter(|t| {
            t.id != task.id
                && t.closed_at.is_none()
                && t.status != Some(ExecutionStatus::Succeeded)
                && !task.depends_on.contains(&t.id)
                && t.title.to_lowercase().contains(&query)
        })
        .collect();
    let mut list = div().flex().flex_col();
    for other in found.iter().take(DEPENDS_SHOWN) {
        let (id, on) = (task.id.clone(), other.id.clone());
        list = list.child(
            focusable(
                div()
                    .id(SharedString::from(format!("dep-{on}")))
                    .flex()
                    .items_center()
                    .px_2()
                    .py_1()
                    .rounded(theme::radius_small())
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(other.title.clone())
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
            )
            .child(div().min_w_0().truncate().child(other.title.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                let search = this.prepare.dep_search.clone();
                search.update(cx, |i, cx| i.set_value("", window, cx));
                let (id, on) = (id.clone(), on.clone());
                this.call(
                    window,
                    cx,
                    move |client| client.add_dependency(&id, &on),
                    |_, (), _, _| {},
                );
            })),
        );
    }
    if found.is_empty() {
        list = list.child(muted(tr("ui.new_task.depends_empty")));
    } else if found.len() > DEPENDS_SHOWN {
        list = list.child(muted(trn(
            "ui.new_task.depends_more",
            found.len() - DEPENDS_SHOWN,
        )));
    }
    column.child(list)
}

fn work_mode(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().gap_2();
    for (id, key, value) in [
        ("mode-worktree", "ui.mode.worktree", WorkMode::Worktree),
        (
            "mode-branch",
            "ui.mode.current_branch",
            WorkMode::CurrentBranch,
        ),
    ] {
        row = row.child(
            choice(id, tr(key), shell.prepare.mode == value).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.prepare.mode = value;
                    cx.notify();
                },
            )),
        );
    }
    row
}

fn repo_choice(shell: &Shell, all: &[String], cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().gap_2();
    let kept = all.len()
        - all
            .iter()
            .filter(|r| shell.prepare.without.contains(*r))
            .count();
    for repo in all {
        let on = !shell.prepare.without.contains(repo);
        let repo = repo.clone();
        row = row.child(
            choice(SharedString::from(format!("repo-{repo}")), repo.clone(), on).on_click(
                cx.listener(move |this, _, _, cx| {
                    let without = &mut this.prepare.without;
                    // The last one stays: a run works somewhere.
                    if !without.remove(&repo) && kept > 1 {
                        without.insert(repo.clone());
                    }
                    cx.notify();
                }),
            ),
        );
    }
    row
}

fn criteria(shell: &Shell) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(Textarea::new(&shell.prepare.criteria).aria_label(tr("ui.prepare.criteria")))
        .child(muted(tr("ui.prepare.criteria_hint")))
}

fn options_card(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let open = shell.prepare.options_open;
    let mark = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let head = focusable(
        div()
            .id("prepare-options")
            .flex()
            .items_center()
            .gap_2()
            .px_6()
            .py_4()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.prepare.options"))
            .aria_expanded(open),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.prepare.options_open = !this.prepare.options_open;
        cx.notify();
    }))
    .child(icon(mark, ICON_SMALL))
    .child(label(tr("ui.prepare.options")))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(muted(tr("ui.prepare.options_hint"))),
    );
    let mut view = card().rounded(theme::radius_section()).child(head);
    if !open {
        return view;
    }
    let all = repos(shell, task);
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(22.))
        .px_6()
        .pb_6()
        .child(block("ui.prepare.plan", planning(shell, task, cx)))
        .child(block("ui.prepare.depends", depends(shell, task, cx)))
        .child(block("ui.prepare.criteria", criteria(shell)))
        .child(block("ui.prepare.mode", work_mode(shell, cx)));
    if all.len() > 1 {
        body = body.child(block("ui.prepare.repos", repo_choice(shell, &all, cx)));
    }
    if let Some(ticket) = task.ticket_url.clone() {
        let url = ticket.clone();
        body = body.child(block(
            "ui.calm.sheet.ticket",
            div()
                .id("prepare-ticket")
                .text_color(c(theme::LINK))
                .cursor_pointer()
                .child(ticket)
                .on_click(move |_, _, _| {
                    let _ = crate::opener::open_url(&url);
                }),
        ));
    }
    view = view.child(body);
    view
}

/// The page of a task never started.
pub fn render(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    sync(shell, task, window, cx);
    let shell: &Shell = shell;
    let st = &shell.prepare;
    let weak = cx.weak_entity();
    let text = Textarea::new(&st.text)
        .aria_label(tr("ui.prepare.what"))
        .on_paste(move |item, window, app| {
            let files = description::incoming(item);
            if files.is_empty() {
                return false;
            }
            // After the paste action: the box is still busy with it.
            let weak = weak.clone();
            window.defer(app, move |window, app| {
                let _ = weak.update(app, |shell, cx| receive(shell, files, window, cx));
            });
            true
        });
    let chips = shell
        .store
        .task(&task.id)
        .map(|card| description::chips(shell, card, cx))
        .unwrap_or_default();
    let files = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            square_button(
                "prepare-attach",
                AppIcon::Attach,
                vec![tr("ui.files.add")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|_, _, window, cx| description::pick_files(receive, window, cx))),
        )
        .children(chips)
        .child(muted(tr("ui.files.hint")));
    let projects = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(pickers::project_chips(
            shell,
            Place::Prepare,
            &task.projects,
            set_projects,
            cx,
        ))
        .child(muted(tr("ui.thread.projects.hint")));
    let what = card()
        .rounded(theme::radius_section())
        .gap(px(22.))
        .p_6()
        .child(block("ui.prepare.what", text))
        .child(
            block("ui.prepare.files", files)
                .children(description::failures_box(shell, &task.id, cx)),
        )
        .child(block("ui.prepare.projects", projects));
    let notice = st.notice.map(|key| note(AppIcon::CircleAlert, tr(key)));
    div()
        .id("prepare")
        .size_full()
        .overflow_y_scroll()
        .bg(c(theme::BG))
        .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            receive(this, description::dropped(paths), window, cx)
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(20.))
                .w_full()
                .max_w(px(908.))
                .mx_auto()
                .px_6()
                .py_6()
                .child(top_bar(shell, task, cx))
                .children(notice)
                .children(blocked(shell, task))
                .child(
                    Input::new(&st.title)
                        .appearance(false)
                        .aria_label(tr("ui.prepare.title"))
                        .h(px(48.))
                        .px_0()
                        .text_size(px(28.))
                        .line_height(px(38.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(what)
                .child(options_card(shell, task, cx)),
        )
        .into_any_element()
}

/// The name and the criteria of a task already started, saved as they are typed; then
/// "delete". At the end of its Description page.
pub fn details(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let mut column = div().flex().flex_col().gap(px(28.));
    if task.closed_at.is_none() {
        sync(shell, task, window, cx);
        let name = Input::new(&shell.prepare.title).aria_label(tr("ui.prepare.title"));
        column = column
            .child(block("ui.prepare.title", name))
            .child(block("ui.prepare.criteria", criteria(shell)));
    }
    let (id, title) = (task.id.clone(), task.title.clone());
    column.child(
        div().flex().child(
            tall(button_with_icon(
                "details-delete",
                AppIcon::Trash,
                tr("ui.delete_task.button"),
                BtnKind::Secondary,
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                delete_task::ask(this, &id, &title, window, cx)
            })),
        ),
    )
}

/// Demo: the page with its options unfolded.
pub fn demo_options(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(task) = shell.store.board_task(task).cloned() {
        sync(shell, &task, window, cx);
    }
    shell.prepare.options_open = true;
}

#[cfg(test)]
mod tests {
    use super::{Fields, is_news};

    fn fields(title: &str, description: &str, criteria: &[&str]) -> Fields {
        Fields {
            title: title.into(),
            description: description.into(),
            criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let saved = fields("Trier", "a\nb", &["x"]);
        assert!(
            saved
                .change_to(&fields("Trier ", "a\r\nb\n", &["x"]))
                .is_none()
        );
        let change = saved.change_to(&fields("", "a\nc", &["x"])).unwrap();
        assert_eq!(change.title, None);
        assert_eq!(change.description.as_deref(), Some("a\nc"));
        assert_eq!(change.criteria, None);
        let change = saved.change_to(&fields("Tri", "a\nb", &[])).unwrap();
        assert_eq!(change.title.as_deref(), Some("Tri"));
        assert_eq!(change.criteria, Some(vec![]));
    }

    #[test]
    fn a_change_made_elsewhere_never_drops_what_is_typed() {
        let (old, new) = (fields("a", "", &[]), fields("b", "", &[]));
        // Saved here, the board still has the old text.
        assert!(!is_news(&old, &old, &new, &new));
        // Then it catches up.
        assert!(!is_news(&new, &old, &new, &new));
        // Changed elsewhere.
        assert!(is_news(&new, &old, &old, &old));
        // Changed elsewhere, but something is being typed.
        assert!(!is_news(&new, &old, &old, &fields("ac", "", &[])));
    }
}
