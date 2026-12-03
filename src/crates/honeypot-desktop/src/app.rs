//! The shell: shared header, navigation, project switcher, event pump and the modal launch dialog.
//! Each screen lives in `screens/` and only draws its part.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::{
    agents, chats, close_task, cockpit, concierge, config, global_settings, home, inbox, kanban,
    launch, lifecycle, new_task, onboarding, orchestrations, remove_project, review, settings,
    workstreams,
};
use crate::service_process::{ServiceState, Supervisor};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel;

// App-wide keyboard shortcuts (DESIGN.md "Keyboard"). Bound in `bind_keys`, handled on the
// shell root, so they work from every screen.
actions!(
    honeypot,
    [
        /// Ctrl+N: the "New task" screen.
        NewTask,
        /// Ctrl+1 … Ctrl+4: the sections of the header, in order.
        GoHome,
        GoTasks,
        GoChats,
        GoConfig,
        /// Esc: closes the menu or dialog on top.
        CloseDialog,
    ]
);

/// Key context of the shell root. A screen adds its own context on its root element (see
/// DESIGN.md "Keyboard").
pub const KEY_CONTEXT: &str = "HoneyPot";

/// `primary!("n")`: the key with the platform's command modifier, Cmd on macOS and Ctrl
/// elsewhere, as the `&'static str` that `KeyBinding::new` wants. (It does not know the OS, so
/// it cannot parse `secondary-`.)
#[cfg(target_os = "macos")]
macro_rules! primary {
    ($key:literal) => {
        concat!("cmd-", $key)
    };
}
#[cfg(not(target_os = "macos"))]
macro_rules! primary {
    ($key:literal) => {
        concat!("ctrl-", $key)
    };
}
#[allow(unused_imports)] // for the screens' own bindings
pub(crate) use primary;

/// Registers the app's key bindings. A screen with its own shortcuts adds its bindings here
/// (`cx.bind_keys(inbox::key_bindings())`).
pub fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([
        KeyBinding::new(primary!("n"), NewTask, ctx),
        KeyBinding::new(primary!("1"), GoHome, ctx),
        KeyBinding::new(primary!("2"), GoTasks, ctx),
        KeyBinding::new(primary!("3"), GoChats, ctx),
        KeyBinding::new(primary!("4"), GoConfig, ctx),
        KeyBinding::new("escape", CloseDialog, ctx),
    ]);
    cx.bind_keys(crate::screens::home::key_bindings());
    cx.bind_keys(crate::screens::cockpit::key_bindings());
    cx.bind_keys(crate::screens::inbox::key_bindings());
    cx.bind_keys(crate::screens::review::key_bindings());
    cx.bind_keys(crate::screens::description::key_bindings());
}

/// Logical window width under which the header is compact: tighter sections and the live
/// counters folded into one chip. The section labels show at every width.
const HEADER_COMPACT_BELOW: f32 = 1560.;
/// Logical window width from which the live counters are spelled out in the header.
const HEADER_WIDE_FROM: f32 = 1900.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeaderSize {
    Compact,
    Regular,
    Wide,
}

impl HeaderSize {
    fn of(width: f32) -> Self {
        if width < HEADER_COMPACT_BELOW {
            Self::Compact
        } else if width < HEADER_WIDE_FROM {
            Self::Regular
        } else {
            Self::Wide
        }
    }
}

/// The header sections, in order: `(element id, label key, icon, section)`. Ctrl+1 … Ctrl+4
/// follow this order (DESIGN.md "Navigation").
const NAV: [(&str, &str, AppIcon, NavTarget); 4] = [
    ("nav-home", "ui.nav.home", AppIcon::Home, NavTarget::Home),
    (
        "nav-tasks",
        "ui.nav.tasks",
        AppIcon::NavTasks,
        NavTarget::Tasks,
    ),
    ("nav-chats", "ui.nav.chats", AppIcon::Chat, NavTarget::Chats),
    (
        "nav-config",
        "ui.nav.config",
        AppIcon::Settings,
        NavTarget::Config,
    ),
];

/// A header section. Several routes belong to one section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTarget {
    /// The dashboard, with the decision series and the review it opens.
    Home,
    /// The task list (with the task screen) or the kanban.
    Tasks,
    Chats,
    /// Projects, agents, orchestrations and this machine.
    Config,
}

impl NavTarget {
    /// The section a route belongs to (`None` for "New task", reached from its button).
    pub fn of(route: &Route) -> Option<Self> {
        match route {
            Route::Home | Route::Inbox | Route::Review(_) => Some(Self::Home),
            Route::Cockpit | Route::Kanban => Some(Self::Tasks),
            Route::Chats => Some(Self::Chats),
            Route::Settings
            | Route::GlobalSettings
            | Route::Agents
            | Route::Orchestrations
            | Route::Concierge => Some(Self::Config),
            Route::NewTask => None,
        }
    }
}

/// "Ctrl+<key>" for a tooltip.
pub fn shortcut_text(key: &str) -> SharedString {
    trf("ui.header.shortcut", &[("key", key.to_string())])
}

/// The screens. The header has four sections ([`NavTarget`]); the routes keep their older names
/// (`Cockpit` is the task list with the task screen, `Settings` the projects page of the
/// configuration) so every `--screen` name still opens the same screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The dashboard (default).
    Home,
    Cockpit,
    /// The decision series ("À ton tour"), opened from the Home.
    Inbox,
    Kanban,
    NewTask,
    Review(TaskId),
    Orchestrations,
    Agents,
    Chats,
    /// The concierge (spec §17): agent, schedule and budget.
    Concierge,
    Settings,
    /// Settings of the machine: root folder, language, notifications, harnesses.
    GlobalSettings,
}

impl Route {
    /// Name used by `--screen` on the command line.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "home" | "home-empty" => Self::Home,
            name if crate::client::concierge::MockCase::of_screen(name)
                .is_some_and(|_| name.starts_with("home-")) =>
            {
                Self::Home
            }
            "cockpit" | "tasks" => Self::Cockpit,
            "config" => Self::Settings,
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
            "concierge-settings" | "concierge-settings-new" | "concierge-settings-error" => {
                Self::Concierge
            }
            name => return crate::demo::route(name),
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
    /// The workstreams of the task screen: chosen pill, "add" and "correct" dialogs.
    pub workstreams: workstreams::WorkstreamsState,
    /// Confirmation of "remove the project" (project settings).
    pub remove_project: Option<remove_project::RemoveProjectDialog>,
    /// "Close the task" dialog, with its report once closed.
    pub close_task: Option<close_task::CloseTaskDialog>,
    /// The "Closed" section of the task list.
    pub closed_tasks: close_task::ClosedTasksState,
    pub cockpit: cockpit::CockpitState,
    pub home: home::HomeState,
    /// The view of the Tasks section the user left: the list (`Cockpit`) or the kanban.
    pub last_tasks: Route,
    /// The page of the Configuration section the user left.
    pub last_config: Route,
    /// `--screen tooltips` (mock): the tooltips drawn side by side, to review them.
    pub tooltip_gallery: bool,
    pub inbox: inbox::InboxState,
    pub kanban: kanban::KanbanState,
    pub new_task: new_task::NewTaskState,
    pub review: review::ReviewState,
    pub orchestrations: orchestrations::OrchState,
    pub agents: agents::AgentsState,
    pub settings: settings::SettingsState,
    pub chats: chats::ChatsState,
    pub concierge_page: concierge::ConciergeState,
    /// The local service: started, watched and restarted by the app.
    pub service: Supervisor,
    /// Service state at the last pump: a change redraws and reloads.
    service_seen: ServiceState,
    /// First launch, connection and failed start screens.
    pub startup: onboarding::StartupState,
    pub global: global_settings::GlobalSettingsState,
    /// An image of a conversation shown large, over the screen.
    pub lightbox: Option<Arc<Image>>,
    /// The Description tab of the task screen: its drafts and uploads.
    pub description: crate::screens::description::DescriptionState,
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
            workstreams: Default::default(),
            remove_project: None,
            close_task: None,
            closed_tasks: close_task::ClosedTasksState::default(),
            cockpit: cockpit::CockpitState::new(window, cx),
            home: home::HomeState::new(cx),
            last_tasks: Route::Cockpit,
            last_config: Route::Settings,
            tooltip_gallery: false,
            inbox: inbox::InboxState::default(),
            kanban: kanban::KanbanState::new(window, cx),
            new_task: new_task::NewTaskState::new(window, cx),
            review: review::ReviewState::new(window, cx),
            orchestrations: orchestrations::OrchState::default(),
            agents: agents::AgentsState::default(),
            settings: settings::SettingsState::default(),
            chats: chats::ChatsState::new(window, cx),
            concierge_page: concierge::ConciergeState::new(window, cx),
            service_seen: service.state(),
            service,
            startup: onboarding::StartupState::new(window, cx),
            global: global_settings::GlobalSettingsState::default(),
            lightbox: None,
            description: crate::screens::description::DescriptionState::new(window, cx),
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
            Route::Concierge => concierge::reload_quietly(self),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::NewTask => self.new_task.fill(&self.store),
            Route::Home | Route::Inbox | Route::Kanban | Route::GlobalSettings => {}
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
        match NavTarget::of(&route) {
            Some(NavTarget::Tasks) => self.last_tasks = route.clone(),
            Some(NavTarget::Config) => self.last_config = route.clone(),
            _ => {}
        }
        self.route = route;
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Opens a header section: Tasks and Configuration come back to the view the user left.
    pub fn go_section(&mut self, target: NavTarget, window: &mut Window, cx: &mut Context<Self>) {
        let route = match target {
            NavTarget::Home => Route::Home,
            NavTarget::Tasks => self.last_tasks.clone(),
            NavTarget::Chats => Route::Chats,
            NavTarget::Config => self.last_config.clone(),
        };
        self.go(route, window, cx);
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
            Route::Concierge => concierge::load(self, window, cx),
            Route::Chats => {
                let projects = self.store.projects.clone();
                self.chats
                    .load(self.project.clone(), &projects, &mut self.store)
            }
            Route::NewTask => self.new_task.prepare(self.project.clone(), &self.store),
            Route::Home | Route::Inbox | Route::Kanban => {}
        }
    }

    /// The task shown first in the cockpit: a running one, else the first task.
    fn default_task(&self) -> Option<TaskId> {
        let project = self.project.as_ref().map(|p| p.as_str());
        let groups = viewmodel::group_tasks(&self.store.tasks, &self.store.inbox, project);
        groups
            .into_iter()
            .flat_map(|(_, cards)| cards)
            .next()
            .map(|t| t.id)
    }

    /// Opens the header section `index` (Ctrl+1 to Ctrl+4). Not while the service is down: the
    /// start-up screens have no sections.
    fn go_nav(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.service.state(), ServiceState::Running { .. }) {
            self.go_section(NAV[index].3, window, cx);
        }
    }

    /// What waits for the human in the filtered project: the header badge, the Home and the
    /// task list read this one count.
    pub fn your_turn(&self) -> viewmodel::YourTurnCount {
        viewmodel::your_turn_count(
            &self.store.tasks,
            &self.store.inbox,
            self.project.as_ref().map(|p| p.as_str()),
        )
    }

    pub fn open_task(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.cockpit.select(task, &mut self.store, window, cx);
        self.go(Route::Cockpit, window, cx);
    }

    /// Opens the project switcher menu and reads what it offers to add.
    pub fn open_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu = true;
        self.load_addable_projects(window, cx);
        cx.notify();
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

    /// Closes what sits on top: the image, the project menu, then a dialog. A dialog that is
    /// working (`busy`) stays. Returns `false` when nothing was open.
    ///
    /// A screen with its own dialog adds one line here, so Esc closes it too.
    pub fn close_top_dialog(&mut self) -> bool {
        if self.lightbox.take().is_some() {
            return true;
        }
        if self.project_menu {
            self.project_menu = false;
            return true;
        }
        if crate::screens::description::close_dialog(self) {
            return true;
        }
        if self.close_task.as_ref().is_some_and(|d| !d.busy) {
            self.close_task = None;
            return true;
        }
        if self.remove_project.as_ref().is_some_and(|d| !d.busy) {
            self.remove_project = None;
            return true;
        }
        if self.cockpit.life.confirm.is_some() && self.cockpit.life.busy.is_none() {
            self.cockpit.life.confirm = None;
            return true;
        }
        if std::mem::take(&mut self.review.confirm_rollback) {
            return true;
        }
        if agents::close_dialog(self)
            || orchestrations::close_dialog(self)
            || settings::close_dialog(self)
        {
            return true;
        }
        if self.workstreams.add.as_ref().is_some_and(|d| !d.busy) {
            self.workstreams.add = None;
            return true;
        }
        if self.workstreams.correct.take().is_some() {
            return true;
        }
        // Screen-owned dialogs: add a line above this one.
        self.launch.take().is_some()
    }

    /// For a screen with its own shortcuts: call it from the screen's render with the focus
    /// handle its root element tracks. When focus sits on the shell itself (nothing more
    /// specific is focused), it moves to the screen root, so the screen's key context is active
    /// without a click. The shell shortcuts keep working: the screen root is inside the shell.
    pub fn claim_focus(&self, handle: &FocusHandle, window: &mut Window, cx: &mut App) {
        if self.focus.is_focused(window) {
            handle.focus(window, cx);
        }
    }

    fn nav_item(
        &self,
        index: usize,
        badge: Option<viewmodel::YourTurnCount>,
        size: HeaderSize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, key, name, target) = NAV[index];
        let selected = NavTarget::of(&self.route) == Some(target);
        let label = tr(key);
        let mut item = div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(32.))
            .px(px(if size == HeaderSize::Compact { 8. } else { 10. }))
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .cursor_pointer()
            .role(Role::Tab)
            .aria_label(label.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.go_section(target, window, cx)))
            .child(icon(name, ICON))
            .child(label.clone());
        item = if selected {
            item.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
        } else {
            item.text_color(c(theme::TEXT_SUBTLE))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
        };
        let count = badge.filter(|n| n.decisions + n.tasks > 0);
        if let Some(n) = count {
            // The one accent of the header: what waits for the user. It counts decisions; the
            // tooltip says on how many tasks, in the words of the Home and the task list.
            let shown = if n.decisions > 0 {
                n.decisions
            } else {
                n.tasks
            };
            item = item.child(
                div()
                    .min_w(px(18.))
                    .px(px(5.))
                    .rounded_full()
                    .bg(c(theme::ACCENT))
                    .text_color(c(theme::TEXT))
                    .text_size(px(theme::TEXT_META))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(shown.to_string()),
            );
        }
        let mut tooltip = vec![label, shortcut_text(&(index + 1).to_string())];
        if let Some(n) = count {
            tooltip.insert(
                1,
                trf(
                    "ui.header.your_turn",
                    &[("count", viewmodel::your_turn_text(n))],
                ),
            );
        }
        with_tooltip_lines(focusable(item), tooltip)
    }

    /// Live counters: "2 actifs · 2 en attente", counted by the same function as the Home
    /// groups (in the filtered project). From 1900 px the harness slots follow inline; below,
    /// they are in the tooltip.
    fn counters(&self, size: HeaderSize) -> AnyElement {
        let project = self.project.as_ref().map(|p| p.as_str());
        let live = viewmodel::live_counts(&self.store.tasks, project);
        let (active, waiting) = viewmodel::live_counts_texts(live);
        let harnesses = viewmodel::harness_usage_text(&self.store.counters);
        let running_color = if live.running > 0 {
            viewmodel::StateFamily::Runs.color()
        } else {
            theme::TEXT_SUBTLE
        };
        let part = |name: AppIcon, color: u32, text: String| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(icon_colored(name, ICON_SMALL, color))
                .child(text)
        };
        let mut chip = div()
            .id("header-counters")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(28.))
            .px_2()
            .rounded(theme::radius_small())
            .whitespace_nowrap()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_SUBTLE))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(part(
                viewmodel::TaskState::Running.icon(),
                running_color,
                active,
            ))
            .child("·")
            .child(part(
                viewmodel::TaskState::WaitingSlot.icon(),
                theme::TEXT_SUBTLE,
                waiting,
            ));
        if size == HeaderSize::Wide && !harnesses.is_empty() {
            chip = chip
                .child("·")
                .child(div().font_family(theme::MONO).child(harnesses));
        }
        let mut lines = vec![
            tr("ui.header.counters_title"),
            trn("ui.home.calm.running", live.running),
            trn("ui.home.calm.waiting", live.waiting_slot),
        ];
        if !self.store.counters.harnesses.is_empty() {
            lines.push(tr("ui.header.counters_slots"));
            lines.extend(
                self.store
                    .counters
                    .harnesses
                    .iter()
                    .map(|h| SharedString::from(format!("{} {}/{}", h.name, h.used, h.total))),
            );
        }
        with_tooltip_lines(focusable(chip), lines).into_any_element()
    }

    /// The service chip, only when the service has a problem (DESIGN.md "Navigation"): its state
    /// in words, the details in the tooltip. A service that works says nothing.
    fn service_chip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (color, label, long): (u32, SharedString, SharedString) = match self.service.state() {
            ServiceState::Running { .. } if self.store.connection.is_none() => return None,
            ServiceState::Running { .. } => (
                theme::DANGER,
                tr("ui.header.service_unreachable"),
                tr("ui.app.connection_lost"),
            ),
            ServiceState::Connecting => (
                theme::RUNNING,
                tr("ui.service.connecting"),
                tr("ui.service.connecting"),
            ),
            ServiceState::NeedsRoot => (
                theme::ACCENT,
                tr("ui.service.needs_root"),
                tr("ui.service.needs_root"),
            ),
            ServiceState::Failed(_) => (
                theme::DANGER,
                tr("ui.service.stopped"),
                tr("ui.service.stopped"),
            ),
        };
        let mut lines = vec![long];
        if let Some(url) = self.service.url() {
            lines.push(trf("ui.header.service_url", &[("url", url)]));
        }
        if let Some(view) = &self.global.view {
            lines.push(trf(
                "ui.header.service_root",
                &[("path", view.active_root.display().to_string())],
            ));
        }
        lines.push(trf(
            "ui.header.app_version",
            &[("version", env!("CARGO_PKG_VERSION").to_string())],
        ));
        lines.push(tr("ui.header.service_open"));
        let chip = div()
            .id("service-chip")
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(28.))
            .px_2()
            .rounded(theme::radius_small())
            .whitespace_nowrap()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::GlobalSettings, window, cx)))
            .child(status_dot(Some(color)))
            .child(label);
        Some(with_tooltip_lines(focusable(chip), lines))
    }

    fn header(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = HeaderSize::of(f32::from(window.viewport_size().width));
        let project_label: SharedString = match &self.project {
            Some(p) => settings::project_name(self, p).into(),
            None => tr("ui.header.all_projects"),
        };
        // The count of the Home and the task list, in the filtered project.
        let waiting = self.your_turn();
        let switcher = div()
            .id("project-switcher")
            .flex()
            .flex_shrink(1.)
            .min_w_0()
            .max_w(px(if size == HeaderSize::Compact {
                180.
            } else {
                240.
            }))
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
            .role(Role::Button)
            .aria_label(project_label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.project_menu {
                    this.project_menu = false;
                    cx.notify();
                } else {
                    this.open_project_menu(window, cx);
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(project_label.clone()),
            )
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ));
        let switcher = with_tooltip(focusable(switcher), project_label);
        let mut nav = div().flex().flex_none().items_center().gap_0p5();
        for (index, entry) in NAV.iter().enumerate() {
            let badge = (entry.3 == NavTarget::Home).then_some(waiting);
            nav = nav.child(self.nav_item(index, badge, size, cx));
        }
        let new_task = with_tooltip(
            button_with_icon(
                "new-task",
                AppIcon::Plus,
                tr("ui.header.new_task"),
                BtnKind::Primary,
            ),
            shortcut_text("N"),
        )
        .on_click(cx.listener(|this, _, window, cx| this.go(Route::NewTask, window, cx)));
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
                    .flex_none()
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
            .child(switcher)
            .child(nav)
            .child(div().flex_1())
            .child(self.counters(size))
            .children(self.service_chip(cx))
            .child(new_task)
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
                let row = div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py(px(6.))
                    .rounded(theme::radius_small())
                    .text_size(px(theme::TEXT_SECONDARY))
                    .cursor_pointer()
                    .role(Role::MenuItem)
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(div().flex_1().min_w_0().child(label));
                let mut row = focusable(row);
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
        // Keyboard shortcuts need focus inside the shell. At start, and when the focused element
        // went away (a closed dialog, a removed row), focus comes back to the shell root.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(
                cx.listener(|this, _: &NewTask, window, cx| this.go(Route::NewTask, window, cx)),
            )
            .on_action(cx.listener(|this, _: &GoHome, window, cx| this.go_nav(0, window, cx)))
            .on_action(cx.listener(|this, _: &GoTasks, window, cx| this.go_nav(1, window, cx)))
            .on_action(cx.listener(|this, _: &GoChats, window, cx| this.go_nav(2, window, cx)))
            .on_action(cx.listener(|this, _: &GoConfig, window, cx| this.go_nav(3, window, cx)))
            .on_action(cx.listener(|this, _: &CloseDialog, _, cx| {
                if this.close_top_dialog() {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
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
                Route::Home => home::render(self, window, cx),
                Route::Cockpit => cockpit::render(self, window, cx),
                Route::Inbox => inbox::render(self, window, cx),
                Route::Kanban => kanban::render(self, window, cx),
                Route::NewTask => new_task::render(self, window, cx),
                Route::Review(_) => review::render(self, window, cx),
                // The Configuration section: its sub-navigation, then the page.
                Route::Orchestrations => {
                    let page = orchestrations::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Agents => {
                    let page = agents::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Settings => {
                    let page = settings::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::GlobalSettings => {
                    let page = global_settings::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Concierge => {
                    let page = concierge::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Chats => chats::render(self, window, cx),
            }
        };
        root = root.child(self.header(window, cx));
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
        if let Some(dialog) = workstreams::add_dialog(self, cx) {
            root = root.child(dialog);
        }
        if let Some(dialog) = workstreams::correct_dialog(self, cx) {
            root = root.child(dialog);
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
        if let Some(dialog) = crate::screens::description::delete_dialog(self, cx) {
            root = root.child(dialog);
        }
        if let Some(guard) = settings::guard_overlay(self, cx) {
            root = root.child(guard);
        }
        if self.tooltip_gallery {
            root = root.child(crate::demo::tooltip_gallery(self));
        }
        // Cancel / go back: asked over the whole window, from the cockpit only.
        if self.route == Route::Cockpit
            && let Some(confirm) = lifecycle::confirm_overlay(self, cx)
        {
            root = root.child(confirm);
        }
        root
    }
}
