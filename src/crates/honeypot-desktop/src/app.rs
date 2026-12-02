//! The shell: shared header, navigation, project switcher, event pump and the modal launch dialog.
//! Each screen lives in `screens/` and only draws its part.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trn};
use crate::screens::{
    agents, chats, close_task, cockpit, global_settings, inbox, kanban, launch, new_task,
    onboarding, orchestrations, remove_project, review, settings,
};
use crate::service_process::{ServiceState, Supervisor};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Cockpit,
    Inbox,
    Kanban,
    NewTask,
    Review(TaskId),
    Orchestrations,
    Agents,
    Chats,
    Settings,
    /// Settings of the machine: root folder, language, notifications, harnesses.
    GlobalSettings,
}

impl Route {
    /// Name used by `--screen` on the command line.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "cockpit" => Self::Cockpit,
            "inbox" | "inbox-empty" => Self::Inbox,
            // The mock demo has one review waiting (`t-theme`).
            "review" | "review-bare" => Self::Review(TaskId::from("t-theme")),
            "kanban" => Self::Kanban,
            "new-task" => Self::NewTask,
            // Editor demos (batch F): the screen and a state of it.
            "orchestrations" | "orch-yaml" | "orch-invalid" | "orch-form-error" | "orch-new"
            | "orch-delete" | "orch-conflict" | "orch-long" | "orch-guard" => Self::Orchestrations,
            "agents" | "agents-yaml" | "agents-invalid" | "agents-form-error" | "agents-new"
            | "agents-name-error" | "agents-delete" | "agents-conflict" | "agents-long"
            | "agents-guard" => Self::Agents,
            "chats" => Self::Chats,
            "settings" => Self::Settings,
            name if settings::DEMOS.contains(&name) => Self::Settings,
            "global-settings" => Self::GlobalSettings,
            _ => return None,
        })
    }
}

pub struct Shell {
    focus: FocusHandle,
    pub store: Store,
    pub route: Route,
    /// Project filter of the header (`None` = all projects).
    pub project: Option<ProjectId>,
    pub project_menu: bool,
    /// Projects of the root folder that can be added (read when the project menu opens).
    pub addable_projects: Vec<ProjectId>,
    pub launch: Option<launch::LaunchDialog>,
    /// Confirmation of "remove the project" (project settings).
    pub remove_project: Option<remove_project::RemoveProjectDialog>,
    /// "Close the task" dialog, with its report once closed.
    pub close_task: Option<close_task::CloseTaskDialog>,
    /// The "Closed" section of the task list.
    pub closed_tasks: close_task::ClosedTasksState,
    pub cockpit: cockpit::CockpitState,
    pub inbox: inbox::InboxState,
    pub kanban: kanban::KanbanState,
    pub new_task: new_task::NewTaskState,
    pub review: review::ReviewState,
    pub orchestrations: orchestrations::OrchState,
    pub agents: agents::AgentsState,
    pub settings: settings::SettingsState,
    pub chats: chats::ChatsState,
    /// The local service: started, watched and restarted by the app.
    pub service: Supervisor,
    /// Service state at the last pump: a change redraws and reloads.
    service_seen: ServiceState,
    /// First launch, connection and failed start screens.
    pub startup: onboarding::StartupState,
    pub global: global_settings::GlobalSettingsState,
    /// An image of a conversation shown large, over the screen.
    pub lightbox: Option<Arc<Image>>,
    events: Receiver<ServiceEvent>,
    tick: u32,
}

impl Shell {
    pub fn new(
        client: Arc<dyn ServiceClient>,
        route: Route,
        service: Supervisor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = client.subscribe();
        let store = Store::new(client);
        let mut shell = Self {
            focus: cx.focus_handle(),
            route,
            project: None,
            project_menu: false,
            addable_projects: Vec::new(),
            launch: None,
            remove_project: None,
            close_task: None,
            closed_tasks: close_task::ClosedTasksState::default(),
            cockpit: cockpit::CockpitState::new(window, cx),
            inbox: inbox::InboxState::default(),
            kanban: kanban::KanbanState::new(window, cx),
            new_task: new_task::NewTaskState::new(window, cx),
            review: review::ReviewState::new(window, cx),
            orchestrations: orchestrations::OrchState::default(),
            agents: agents::AgentsState::default(),
            settings: settings::SettingsState::default(),
            chats: chats::ChatsState::new(window, cx),
            service_seen: service.state(),
            service,
            startup: onboarding::StartupState::new(window, cx),
            global: global_settings::GlobalSettingsState::default(),
            lightbox: None,
            events,
            tick: 0,
            store,
        };
        shell.enter_route(window, cx);
        if matches!(shell.service_seen, ServiceState::Running { .. }) {
            global_settings::load(&mut shell, window, cx);
        }
        // Event pump: the service pushes change notices (and journal lines with the mock).
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                if this
                    .update_in(cx, |shell, window, cx| shell.pump(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        shell
    }

    fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut dirty = false;
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServiceEvent::Log { execution, entry } => {
                    dirty |= self.cockpit.push_log(&execution, entry)
                }
                ServiceEvent::Changed => changed = true,
                ServiceEvent::Connected => {
                    self.store.connection = None;
                    dirty = true;
                }
                ServiceEvent::Disconnected(reason) => {
                    self.store.connection = Some(reason);
                    dirty = true;
                }
            }
        }
        // The service came up, went down or changed root folder.
        let service = self.service.state();
        if service != self.service_seen {
            let up = matches!(service, ServiceState::Running { .. });
            self.service_seen = service;
            if up {
                self.global.view = None;
                global_settings::load(self, window, cx);
                self.enter_route(window, cx);
            }
            changed = true;
        }
        // Images that arrived since the last pump: draw them.
        dirty |= self.store.thumbs.take_arrived();
        self.tick += 1;
        // Also every 2 s: the snapshot refetches what is older than its TTL.
        if changed || self.tick.is_multiple_of(8) {
            self.reload_live(window, cx);
        } else if dirty {
            cx.notify();
        }
    }

    /// Reads again everything on screen. Through the cache this never waits on the network; text
    /// being typed is kept.
    pub fn reload_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store.refresh();
        settings::ensure_names(self, window, cx);
        self.cockpit.reload(&mut self.store);
        match self.route.clone() {
            Route::Cockpit => {
                if self.cockpit.selected.is_none()
                    && let Some(task) = self.default_task()
                {
                    self.cockpit.select(&task, &mut self.store, window, cx);
                }
            }
            Route::Review(task) => self.review.reload(&task, &mut self.store),
            Route::Orchestrations => orchestrations::load(self, window, cx),
            Route::Agents => agents::load(self, window, cx),
            Route::Settings => settings::refresh(self, window, cx),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::NewTask => self.new_task.fill(&self.store),
            Route::Inbox | Route::Kanban | Route::GlobalSettings => {}
        }
        cx.notify();
    }

    /// Runs a client call off the UI thread, then `done` with its value back on the UI thread.
    /// An error goes to the banner. What is on screen is read again in both cases.
    pub fn call<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let client = self.store.client.clone();
        let running = cx
            .background_executor()
            .spawn(async move { job(client.as_ref()) });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                if let Some(value) = shell.store.keep(result) {
                    done(shell, value, window, cx);
                }
                shell.reload_live(window, cx);
            });
        })
        .detach();
    }

    pub fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        // Leaving a project page with unsaved changes asks first.
        if route != self.route && settings::hold(self, settings::Pending::Route(route.clone()), cx)
        {
            self.project_menu = false;
            return;
        }
        self.route = route;
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Loads what the new route needs.
    fn enter_route(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.route.clone() {
            Route::Cockpit => {
                if self.cockpit.selected.is_none() {
                    let first = self.default_task();
                    if let Some(task) = first {
                        self.cockpit.select(&task, &mut self.store, window, cx);
                    }
                }
            }
            Route::Review(task) => self.review.load(&task, &mut self.store, window, cx),
            Route::Orchestrations => orchestrations::load(self, window, cx),
            Route::Agents => agents::load(self, window, cx),
            Route::Settings => {
                settings::enter(self, window, cx);
                if self.global.view.is_none() {
                    global_settings::load(self, window, cx);
                }
            }
            Route::GlobalSettings => global_settings::load(self, window, cx),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::NewTask => self.new_task.prepare(self.project.clone(), &self.store),
            Route::Inbox | Route::Kanban => {}
        }
    }

    /// The task shown first in the cockpit: a running one, else the first task.
    fn default_task(&self) -> Option<TaskId> {
        let project = self.project.as_ref().map(|p| p.as_str());
        let groups = viewmodel::group_tasks(&self.store.tasks, project);
        groups
            .into_iter()
            .flat_map(|(_, cards)| cards)
            .next()
            .map(|t| t.id)
    }

    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.cockpit.select(task, &mut self.store, window, cx);
        self.go(Route::Cockpit, window, cx);
    }

    /// Reads the projects of the root folder not added yet (shown in the project menu).
    fn load_addable_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call(
            window,
            cx,
            |client| client.addable_projects(),
            |shell, list, _, cx| {
                shell.addable_projects = list;
                cx.notify();
            },
        );
    }

    /// Adds a project of the root folder, then filters on it.
    fn add_project(&mut self, project: ProjectId, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu = false;
        let id = project.clone();
        self.call(
            window,
            cx,
            move |client| client.add_project(&id),
            move |shell, (), window, cx| {
                shell.addable_projects.retain(|p| p != &project);
                shell.set_project(Some(project), window, cx);
            },
        );
    }

    /// After a project left HoneyPot: leaves its filter and reads the lists again.
    pub fn forget_project(
        &mut self,
        project: &ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project.as_ref() == Some(project) {
            self.project = None;
        }
        self.load_addable_projects(window, cx);
        self.enter_route(window, cx);
        cx.notify();
    }

    pub fn set_project(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if project != self.project
            && settings::hold(self, settings::Pending::Project(project.clone()), cx)
        {
            self.project_menu = false;
            return;
        }
        self.project = project;
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Switches the language of the whole UI. Text inputs keep their placeholder from creation,
    /// so the screens that own inputs are rebuilt.
    pub fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        honeypot_i18n::set_locale(code);
        self.cockpit = self.cockpit.rebuilt(&mut self.store, window, cx);
        self.kanban = kanban::KanbanState::new(window, cx);
        self.new_task = new_task::NewTaskState::new(window, cx);
        self.review = review::ReviewState::new(window, cx);
        self.chats = chats::ChatsState::new(window, cx);
        self.inbox = inbox::InboxState::default();
        let ready = self.startup.ready;
        self.startup = onboarding::StartupState::new(window, cx);
        self.startup.ready = ready;
        self.enter_route(window, cx);
        cx.notify();
    }

    fn nav_item(
        &self,
        id: &'static str,
        label: SharedString,
        route: Route,
        badge: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = match (&self.route, &route) {
            (Route::Review(_), Route::Inbox) => true,
            (current, wanted) => current == wanted,
        };
        let target = route.clone();
        let mut item = div()
            .id(id)
            .flex()
            .items_center()
            .gap_1p5()
            .px(px(10.))
            .py(px(6.))
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.go(target.clone(), window, cx)))
            .child(label);
        item = if selected {
            item.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
        } else {
            item.text_color(c(theme::TEXT_SUBTLE))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        };
        if let Some(n) = badge.filter(|n| *n > 0) {
            item = item.child(
                div()
                    .px(px(6.))
                    .rounded_full()
                    .bg(c(theme::ACCENT))
                    .text_color(c(theme::TEXT))
                    .text_size(px(theme::TEXT_META))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(n.to_string()),
            );
        }
        item
    }

    fn header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let project_label: SharedString = match &self.project {
            Some(p) => settings::project_name(self, p).into(),
            None => tr("ui.header.all_projects"),
        };
        let waiting = self.store.inbox_of(self.project.as_ref()).count();
        let running = viewmodel::header_running_text(&self.store.counters);
        let queued = trn("ui.header.queued", self.store.counters.queued);
        let harnesses = viewmodel::harness_usage_text(&self.store.counters);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(52.))
            .px_4()
            .bg(c(theme::SURFACE))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(img(crate::logo::header_logo()).size(px(24.)))
                    .child(
                        // Wordmark: "Pot" in the brand gold. A logo, so the accent rule
                        // ("accent = your turn") does not apply here.
                        div()
                            .flex()
                            .text_size(px(16.))
                            .font_weight(FontWeight::BOLD)
                            .child("Honey")
                            .child(div().text_color(c(theme::ACCENT)).child("Pot")),
                    ),
            )
            .child(
                div()
                    .id("project-switcher")
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .px(px(10.))
                    .h(px(32.))
                    .rounded(theme::radius_small())
                    .border_1()
                    .border_color(c(theme::BORDER_STRONG))
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.project_menu = !this.project_menu;
                        if this.project_menu {
                            this.load_addable_projects(window, cx);
                        }
                        cx.notify();
                    }))
                    .child(project_label)
                    .child(div().text_color(c(theme::TEXT_SUBTLE)).child("▾")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_0p5()
                    .child(self.nav_item("nav-tasks", tr("ui.nav.tasks"), Route::Cockpit, None, cx))
                    .child(self.nav_item(
                        "nav-inbox",
                        tr("ui.nav.your_turn"),
                        Route::Inbox,
                        Some(waiting),
                        cx,
                    ))
                    .child(self.nav_item(
                        "nav-kanban",
                        tr("ui.nav.kanban"),
                        Route::Kanban,
                        None,
                        cx,
                    ))
                    .child(self.nav_item(
                        "nav-orch",
                        tr("ui.nav.orchestrations"),
                        Route::Orchestrations,
                        None,
                        cx,
                    ))
                    .child(self.nav_item(
                        "nav-agents",
                        tr("ui.nav.agents"),
                        Route::Agents,
                        None,
                        cx,
                    ))
                    .child(self.nav_item("nav-chats", tr("ui.nav.chats"), Route::Chats, None, cx))
                    .child(self.nav_item(
                        "nav-settings",
                        tr("ui.nav.settings"),
                        Route::Settings,
                        None,
                        cx,
                    )),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .flex_shrink(1.)
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(status_dot(Some(theme::SUCCESS)))
                            .child(running),
                    )
                    .child(queued)
                    .child(harnesses),
            )
            .child(
                onboarding::service_chip_content(self)
                    .id("service-chip")
                    .flex_none()
                    .whitespace_nowrap()
                    .px_2()
                    .h(px(28.))
                    .rounded(theme::radius_small())
                    .cursor_pointer()
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go(Route::GlobalSettings, window, cx)
                    })),
            )
            .child(
                button("new-task", tr("ui.header.new_task"), BtnKind::Primary)
                    .flex_none()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.go(Route::NewTask, window, cx)),
                    ),
            )
    }

    fn project_menu_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut menu = div()
            .absolute()
            .top(px(46.))
            .left(px(120.))
            .w(px(240.))
            .p_1()
            .flex()
            .flex_col()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .rounded(theme::radius_menu())
            .shadow_lg();
        let row =
            |id: SharedString, label: SharedString, sub: Option<SharedString>, selected: bool| {
                let mut row = div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py(px(6.))
                    .rounded(theme::radius_small())
                    .text_size(px(theme::TEXT_SECONDARY))
                    .cursor_pointer()
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(div().flex_1().child(label));
                if let Some(sub) = sub {
                    row = row.child(
                        div()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(sub),
                    );
                }
                if selected {
                    row = row
                        .bg(c(theme::SURFACE_MUTED))
                        .font_weight(FontWeight::SEMIBOLD);
                }
                row
            };
        menu = menu.child(
            row(
                "pm-all".into(),
                tr("ui.header.all_projects"),
                None,
                self.project.is_none(),
            )
            .on_click(cx.listener(|this, _, window, cx| this.set_project(None, window, cx))),
        );
        for project in self.store.projects.clone() {
            let id = project.id.clone();
            let selected = self.project.as_ref() == Some(&id);
            menu = menu.child(
                row(
                    format!("pm-{id}").into(),
                    settings::project_name(self, &id).into(),
                    Some(trn("ui.header.active_tasks", project.active_tasks)),
                    selected,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_project(Some(id.clone()), window, cx)
                })),
            );
        }
        if !self.addable_projects.is_empty() {
            menu = menu.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(tr("ui.header.add_project")),
            );
        }
        for project in self.addable_projects.clone() {
            menu = menu.child(
                row(
                    format!("pa-{project}").into(),
                    project.to_string().into(),
                    None,
                    false,
                )
                .child(icon(AppIcon::Plus, ICON_SMALL))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_project(project.clone(), window, cx)
                })),
            );
        }
        menu.child(div().my_1().h(px(1.)).bg(c(theme::BORDER)))
            .child(
                row("pm-new".into(), tr("ui.project.menu_new"), None, false)
                    .child(icon(AppIcon::Plus, ICON_SMALL))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.project_menu = false;
                        settings::open_create(this, window, cx)
                    })),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .font_family(theme::SANS)
            .text_size(px(theme::TEXT_BODY));
        // Until the service runs: its state (first launch, connecting, failed) and nothing else.
        if !matches!(self.service.state(), ServiceState::Running { .. }) {
            let startup = onboarding::render_startup(self, cx);
            return root
                .child(onboarding::minimal_header(self))
                .child(div().flex_1().min_h_0().child(startup));
        }
        let body = if self.startup.ready {
            onboarding::render_ready(self, cx)
        } else {
            match self.route.clone() {
                Route::Cockpit => cockpit::render(self, window, cx),
                Route::Inbox => inbox::render(self, window, cx),
                Route::Kanban => kanban::render(self, window, cx),
                Route::NewTask => new_task::render(self, window, cx),
                Route::Review(_) => review::render(self, window, cx),
                Route::Orchestrations => orchestrations::render(self, window, cx),
                Route::Agents => agents::render(self, window, cx),
                Route::Chats => chats::render(self, window, cx),
                Route::Settings => settings::render(self, window, cx),
                Route::GlobalSettings => global_settings::render(self, window, cx),
            }
        };
        root = root.child(self.header(cx));
        // A lost connection explains the other errors: it is shown alone.
        let banner = match (&self.store.connection, &self.store.error) {
            (Some(reason), _) => Some(format!("{} {reason}", tr("ui.app.connection_lost"))),
            (None, Some(error)) => Some(format!("{} {error}", tr("ui.app.service_error"))),
            (None, None) => None,
        };
        if let Some(text) = banner {
            root = root.child(
                div()
                    .px_4()
                    .py(px(6.))
                    .bg(c(theme::DANGER_BG))
                    .text_color(c(theme::DANGER))
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(text),
            );
        }
        root = root.child(div().flex_1().min_h_0().child(body));
        if self.project_menu {
            root = root
                .child(
                    div()
                        .id("project-menu-scrim")
                        .absolute()
                        .size_full()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.project_menu = false;
                            cx.notify();
                        })),
                )
                .child(self.project_menu_view(cx));
        }
        if self.launch.is_some() {
            root = root.child(launch::render(self, cx));
        }
        if let Some(image) = self.lightbox.clone() {
            // Click anywhere closes it.
            root = root.child(
                div()
                    .id("lightbox")
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_6()
                    .bg(gpui_kit::black().opacity(0.78))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lightbox = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(img(image).size_full().object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        div()
                            .text_color(gpui_kit::white())
                            .text_size(px(theme::TEXT_SECONDARY))
                            .child(tr("ui.chats.image_close")),
                    ),
            );
        }
        if self.remove_project.is_some() {
            root = root.child(remove_project::render(self, cx));
        }
        if self.close_task.is_some() {
            root = root.child(close_task::render(self, cx));
        }
        root
    }
}
