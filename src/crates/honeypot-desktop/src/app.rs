//! The shell: shared header, navigation, project switcher, event pump and the modal launch dialog.
//! Each screen lives in `screens/` and only draws its part.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId, TaskId};

use crate::screens::{
    add_folder, agent_review, agents, appearance, board, chats, close_task, cockpit, code_changed,
    concierge, decision_queue, decisions, delete_task, global_settings, launch, launch_checks,
    link_picker, new_task, onboarding, orchestrations, pickers, prepare, projects as tree,
    remove_project, review, settings, sign_in, thread,
};
use crate::service_process::{ServiceState, Supervisor};
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::layers;

pub(crate) mod answers;
pub(crate) mod banner;
mod header;
mod navigation;
mod outage;
mod project_mode;
mod projects;
mod render;
mod service_events;
pub mod status_bar;
mod task_mode;
mod visit;

// App-wide keyboard shortcuts (DESIGN.md "Keyboard"). Bound in `bind_keys`, handled on the
// shell root, so they work from every screen.
actions!(
    honeypot,
    [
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

/// Registers the app's key bindings. A screen with its own shortcuts adds its bindings here.
pub fn bind_keys(cx: &mut App) {
    let ctx = Some(KEY_CONTEXT);
    cx.bind_keys([KeyBinding::new("escape", CloseDialog, ctx)]);
    cx.bind_keys(crate::screens::board::key_bindings());
    cx.bind_keys(crate::screens::thread::key_bindings());
    cx.bind_keys(crate::screens::review::key_bindings());
    cx.bind_keys(crate::screens::description::key_bindings());
    cx.bind_keys(honeypot_ui::markdown_box::key_bindings());
}

/// A header section. Several routes belong to one section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTarget {
    /// Every task at a glance.
    Board,
    /// One task: its thread, its agents, its documents.
    Thread,
    /// The groups, their projects, and the tasks of each.
    Projects,
    /// The free chats with an agent.
    Chats,
    /// Settings of the projects, agents, orchestrations and this machine.
    Config,
}

impl NavTarget {
    /// The chats and the Configuration choose their own project: it filters no task, and the one
    /// of the tasks comes back when they are left.
    pub fn has_own_project(self) -> bool {
        matches!(self, Self::Chats | Self::Config)
    }

    /// The section a route belongs to.
    pub fn of(route: &Route) -> Self {
        match route {
            Route::Board | Route::Decisions => Self::Board,
            Route::Thread | Route::Cockpit | Route::Review(_) => Self::Thread,
            Route::Projects => Self::Projects,
            Route::Chats => Self::Chats,
            Route::Settings
            | Route::GlobalSettings
            | Route::Accounts
            | Route::Shortcuts
            | Route::Appearance
            | Route::Agents
            | Route::Orchestrations
            | Route::Concierge
            | Route::Phones
            | Route::Dictation
            | Route::Machines
            | Route::Roles => Self::Config,
        }
    }
}

/// The screens. The header has three views of the tasks and the settings ([`NavTarget`]); some
/// `--screen` names are older than the screens and open the one that took their place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Every task at a glance (default).
    Board,
    /// What waits for the human, one request at a time.
    Decisions,
    /// One task: its conversation, its agents, its documents.
    Thread,
    /// The groups, their projects, and the tasks of each.
    Projects,
    /// The technical details of the run of a task: steps, log, changes.
    Cockpit,
    Review(TaskId),
    Orchestrations,
    Agents,
    Chats,
    /// The concierge (spec §17): agent, schedule and budget.
    Concierge,
    Settings,
    /// Settings of the machine: root folder, language, notifications, harnesses.
    GlobalSettings,
    /// The accounts of the harnesses, and what is left of them.
    Accounts,
    Shortcuts,
    /// The look of the app: its theme.
    Appearance,
    /// Settings › Phones: which phones reach this PC, and how.
    Phones,
    /// Settings › Dictation: the speech model and the microphone.
    Dictation,
    /// Settings › Machines: the computers the agents can work on.
    Machines,
    /// Settings › Team: the model of each role.
    Roles,
}

impl Route {
    /// Name used by `--screen` on the command line.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "board" | "home" | "home-empty" | "kanban" | "inbox" => Self::Board,
            name if honeypot_client::concierge::MockCase::of_screen(name)
                .is_some_and(|_| name.starts_with("home-")) =>
            {
                Self::Board
            }
            "thread" | "tasks" => Self::Thread,
            "tree" => Self::Projects,
            "cockpit" => Self::Cockpit,
            "config" => Self::Settings,
            // The mock demo has one review waiting (`t-theme`).
            "review"
            | "review-bare"
            | "review-hand-edits"
            | "review-shared-edits"
            | "review-moving"
            | "review-again"
            | "review-again-gone" => Self::Review(TaskId::from("t-theme")),
            // One request at a time (`t-menu`).
            name if name.starts_with("review-guide") => Self::Review(TaskId::from("t-menu")),
            // Editor demos (batch F): the screen and a state of it.
            "orchestrations" | "orch-yaml" | "orch-invalid" | "orch-form-error" | "orch-new"
            | "orch-delete" | "orch-conflict" | "orch-long" | "orch-guard" => Self::Orchestrations,
            "agents" | "agents-yaml" | "agents-invalid" | "agents-form-error" | "agents-new"
            | "agents-name-error" | "agents-delete" | "agents-conflict" | "agents-long"
            | "agents-guard" => Self::Agents,
            "chats" => Self::Chats,
            "settings" => Self::Settings,
            name if settings::DEMOS.contains(&name) => Self::Settings,
            "shortcuts" => Self::Shortcuts,
            name if name.starts_with("keys-") => Self::Shortcuts,
            "global-settings" => Self::GlobalSettings,
            "machines"
            | "machines-add"
            | "machines-add-silent"
            | "machines-rename"
            | "machines-remove" => Self::Machines,
            "settings-roles" => Self::Roles,
            name if name.starts_with("project-sheet") => Self::Board,
            name if name.starts_with("agent-review-") => Self::Thread,
            "phones" => Self::Phones,
            name if name.starts_with("phones-") => Self::Phones,
            "dictation" => Self::Dictation,
            name if name.starts_with("dictation-") => Self::Dictation,
            name if name.starts_with("update-settings") || name == "update-linux" => {
                Self::GlobalSettings
            }
            name if name.starts_with("update-") => Self::Board,
            "accounts" => Self::Accounts,
            "appearance" | "appearance-themes" => Self::Appearance,
            "concierge-settings"
            | "concierge-settings-auto"
            | "concierge-settings-new"
            | "concierge-settings-error" => Self::Concierge,
            name => return crate::demo::route(name),
        })
    }
}

pub struct Shell {
    /// Task mode: the window shows this task and nothing else (`task_mode.rs`).
    pub only: Option<TaskId>,
    /// Project mode: the window keeps to this project (`project_mode.rs`).
    pub within: Option<ProjectId>,
    /// The title of the window, in task mode and in project mode.
    titled: String,
    pub(crate) page_view: Option<Entity<render::PageView>>,
    /// What takes the place of something else on the page.
    pub(crate) veils: honeypot_ui::zones::Veils,
    pub(crate) focus: FocusHandle,
    pub store: Store,
    pub route: Route,
    /// Project filter of the header (`None` = all projects).
    pub project: Option<ProjectId>,
    /// The same with a group, for the tasks only. One of the two at most.
    pub group: Option<GroupId>,
    /// The filter of the tasks, put back when the human leaves the Configuration (whose pages
    /// use `project` for the project they edit).
    task_filter: (Option<ProjectId>, Option<GroupId>),
    pub project_menu: bool,
    /// Projects of the root folder that can be added (read when the project menu opens).
    pub addable_projects: Vec<ProjectId>,
    pub launch: Option<launch::LaunchDialog>,
    /// What the launches being prepared will do.
    pub checks: launch_checks::ChecksState,
    /// A folder dropped on the window, to add as a project.
    pub add_folder: add_folder::AddFolderState,
    /// Confirmation of "remove the project" (project settings).
    pub remove_project: Option<remove_project::RemoveProjectDialog>,
    /// "Close the task" dialog, with its report once closed.
    pub close_task: Option<close_task::CloseTaskDialog>,
    /// "To try": what only the human can check, over all the tasks.
    pub to_try: Option<crate::screens::to_try::ToTry>,
    /// An answer held back because the code changed.
    pub code_changed: Option<code_changed::CodeChanged>,
    /// "Delete the task" dialog: what would be lost, then the deletion.
    pub delete_task: Option<delete_task::DeleteTaskDialog>,
    pub pull_request: Option<crate::screens::pull_request::PullRequestDialog>,
    /// The number on the icon of the task bar.
    badge: crate::badge::Badge,
    /// On-demand task folder sizes for the board selection.
    pub cleanup: Option<crate::screens::group_actions::cleanup::Cleanup>,
    /// "Close all" or "Delete all" on a group of tasks: the question, then how it goes.
    pub group_batch: Option<honeypot_view::group_actions::Batch>,
    /// The menu open in a form (who does the work, projects to add).
    pub open_menu: Option<pickers::Menu>,
    /// The menu last opened with a right click, and where the mouse was (`context_menu.rs`).
    pub menu_at: Option<(pickers::Menu, Point<Pixels>)>,
    /// The search of the menus that show the tree of the groups.
    pub picker_search: Entity<InputState>,
    /// The groups unfolded in the menu that shows the tree: none when it opens.
    pub picker_unfolded: HashSet<GroupId>,
    /// The harness whose models the picker shows, before one is chosen: `None`, the one in use.
    pub engine_shown: Option<String>,
    pub sign_in: sign_in::SignInBar,
    /// The dialog of the Accounts page.
    pub accounts: Option<crate::screens::accounts::Dialog>,
    pub accounts_page: crate::screens::accounts::PageState,
    /// The messages on their way, in every conversation.
    pub(crate) outbox: crate::screens::conversation::Messages,
    /// The sheet of a project, over any screen.
    pub sheets: crate::screens::project_sheet::ProjectSheets,
    pub cockpit: cockpit::CockpitState,
    pub thread: thread::ThreadState,
    pub board: board::BoardState,
    pub tree: tree::TreeState,
    /// The page of the Configuration section the user left.
    pub last_config: Route,
    /// `--screen tooltips` (mock): the tooltips drawn side by side, to review them.
    pub tooltip_gallery: bool,
    pub decisions: decisions::DecisionsState,
    /// The pass through what waits for the human.
    pub queue: decision_queue::DecisionQueueState,
    pub points: crate::screens::points::Points,
    /// The reviews by another agent: what the human chose and did not send.
    pub agent_review: agent_review::AgentReviews,
    pub roles: crate::screens::roles::RolesPage,
    pub shortcuts: crate::screens::shortcuts::Shortcuts,
    pub palette: crate::screens::command_palette::Palette,
    /// The words that filter the tasks, on the Board and in the list of the Thread.
    pub filter: crate::screens::task_filter::TaskFilter,
    pub new_task: new_task::NewTaskState,
    /// The page of a task never started.
    pub prepare: prepare::PrepareState,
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
    pub(crate) update: crate::screens::app_update::UpdateState,
    pub(crate) phones: global_settings::phones::PhonesState,
    pub(crate) machines: crate::screens::machines::MachinesPage,
    /// What the person says goes in a text field.
    pub(crate) dictation: crate::dictation::Dictation,
    pub(crate) dictation_page: crate::screens::dictation::DictationPage,
    pub status_bar: status_bar::StatusBar,
    pub appearance: appearance::AppearanceState,
    /// An image of a conversation shown large, over the screen.
    pub lightbox: Option<Arc<Image>>,
    /// The Description tab of the task screen: its drafts and uploads.
    pub description: crate::screens::description::DescriptionState,
    /// The task whose page the service knows to be on screen in this window.
    page_seen: Option<TaskId>,
    summary_exposure: Option<visit::Exposure>,
    events: Receiver<ServiceEvent>,
    tick: u32,
    live: service_events::LiveRefresh,
    answers: answers::Answers,
}

impl Shell {
    pub fn new(
        client: Arc<dyn ServiceClient>,
        route: Route,
        service: Supervisor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with(Store::new(client), None, route, service, window, cx)
    }

    fn with(
        store: Store,
        only: Option<TaskId>,
        route: Route,
        service: Supervisor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak = cx.weak_entity();
        honeypot_ui::markdown::on_enlarge(window, cx, move |image, cx| {
            let _ = weak.update(cx, |shell, cx| {
                shell.lightbox = Some(image);
                cx.notify();
            });
        });
        let events = store.client.subscribe();
        let mut shell = Self {
            only,
            within: None,
            titled: String::new(),
            focus: cx.focus_handle(),
            route,
            project: None,
            group: None,
            task_filter: (None, None),
            project_menu: false,
            addable_projects: Vec::new(),
            launch: None,
            checks: launch_checks::ChecksState::default(),
            outbox: Default::default(),
            add_folder: add_folder::AddFolderState::default(),
            remove_project: None,
            close_task: None,
            to_try: None,
            code_changed: None,
            delete_task: None,
            pull_request: None,
            badge: Default::default(),
            cleanup: None,
            group_batch: None,
            open_menu: None,
            menu_at: None,
            picker_search: link_picker::search_box(window, cx),
            picker_unfolded: HashSet::new(),
            engine_shown: None,
            sign_in: sign_in::SignInBar::default(),
            accounts: None,
            accounts_page: Default::default(),
            sheets: crate::screens::project_sheet::ProjectSheets::new(window, cx),
            cockpit: cockpit::CockpitState::new(window, cx),
            thread: thread::ThreadState::new(cx),
            board: board::BoardState::new(cx),
            tree: tree::TreeState::new(window, cx),
            last_config: Route::Settings,
            tooltip_gallery: false,
            decisions: decisions::DecisionsState::default(),
            queue: decision_queue::DecisionQueueState::new(cx),
            page_view: None,
            veils: Default::default(),
            points: crate::screens::points::Points::default(),
            agent_review: agent_review::AgentReviews::new(cx),
            roles: crate::screens::roles::RolesPage::default(),
            shortcuts: crate::screens::shortcuts::Shortcuts::new(window, cx),
            palette: crate::screens::command_palette::Palette::new(window, cx),
            filter: crate::screens::task_filter::TaskFilter::new(window, cx),
            new_task: new_task::NewTaskState::new(window, cx),
            prepare: prepare::PrepareState::new(window, cx),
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
            update: crate::screens::app_update::UpdateState::new(cx),
            phones: global_settings::phones::PhonesState::default(),
            machines: Default::default(),
            dictation: Default::default(),
            dictation_page: Default::default(),
            status_bar: status_bar::StatusBar::new(),
            appearance: appearance::AppearanceState::default(),
            lightbox: None,
            description: crate::screens::description::DescriptionState::new(window, cx),
            page_seen: None,
            summary_exposure: None,
            events,
            tick: 0,
            live: Default::default(),
            answers: Default::default(),
            store,
        };
        crate::reduced_motion::follow(window, cx);
        // What had the keyboard is gone: a dialog, the search of a menu, a row.
        cx.on_focus_lost(window, |_, window, cx| layers::lost(window, cx))
            .detach();
        let id = window.window_handle().window_id();
        cx.on_release(move |shell, cx| shell.end_visit(id, cx))
            .detach();
        shell.enter_route(window, cx);
        let up = matches!(shell.service_seen, ServiceState::Running { .. });
        // The window of a task shows none of the settings of the machine.
        if up && shell.is_main() {
            global_settings::load(&mut shell, window, cx);
        }
        // Event pump: the service pushes change notices (and journal lines with the mock).
        shell.follow_service(window, cx);
        shell
    }

    /// Switches the language of the whole UI. Text inputs keep their placeholder from creation,
    /// so the screens that own inputs are rebuilt.
    pub fn set_language(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        honeypot_i18n::set_locale(code);
        self.say_again(window, cx);
        for (handle, shell) in crate::task_windows::others(self, cx) {
            let _ = handle.update(cx, |_, window, cx| {
                shell.update(cx, |shell, cx| shell.say_again(window, cx));
            });
        }
    }

    /// The language is another one.
    fn say_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cockpit = self.cockpit.rebuilt(&mut self.store, window, cx);
        self.thread.say_hints(window, cx);
        self.picker_search = link_picker::search_box(window, cx);
        self.tree = tree::TreeState::new(window, cx);
        self.palette = crate::screens::command_palette::Palette::new(window, cx);
        self.filter = self.filter.rebuilt(window, cx);
        self.new_task = new_task::NewTaskState::new(window, cx);
        self.prepare = prepare::PrepareState::new(window, cx);
        self.review = self.review.rebuilt(window, cx);
        agent_review::rebuild_reasons(self, window, cx);
        self.chats = chats::ChatsState::new(window, cx);
        self.decisions.say_hints(window, cx);
        self.sheets.say_hints(window, cx);
        self.startup = self.startup.rebuilt(window, cx);
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Closes what sits on top: a menu, then the dialogs, the last one drawn first, then what a
    /// page opened in itself. A dialog that is working (`busy`) stays, and so does what is under
    /// it. Returns `false` when nothing was open.
    ///
    /// A new dialog adds one line here, so Esc closes it too.
    pub fn close_top_dialog(&mut self, cx: &App) -> bool {
        // The list closes first, then the window it stands in.
        if let Some(pickers::Menu::AskReview { list: Some(_) }) = self.open_menu {
            self.open_menu = Some(pickers::Menu::AskReview { list: None });
            return true;
        }
        if self.open_menu.take().is_some()
            || std::mem::take(&mut self.project_menu)
            || self.status_bar.close()
        {
            return true;
        }
        if self.thread.quitting.take().is_some()
            || self.lightbox.take().is_some()
            || appearance::close_dialog(self)
        {
            return true;
        }
        if self.add_folder.is_open() {
            add_folder::close(self);
            return true;
        }
        if global_settings::phones::close_dialog(self) {
            return true;
        }
        if self.update.close() || self.code_changed.take().is_some() {
            return true;
        }
        if self.points.close() {
            return true;
        }
        if new_task::back(self) || new_task::close(self) {
            return true;
        }
        if self.cockpit.life.confirm.is_some() {
            if self.cockpit.life.busy.is_none() {
                self.cockpit.life.confirm = None;
            }
            return true;
        }
        if settings::close_guard(self)
            || self.thread.leaving.take().is_some()
            || thread::close_notes(self)
        {
            return true;
        }
        if crate::screens::description::close_dialog(self) {
            return true;
        }
        if self.pull_request.take().is_some() {
            return true;
        }
        if crate::screens::group_actions::cleanup::close(self) {
            return true;
        }
        if delete_task::close(self) {
            return true;
        }
        if crate::screens::group_actions::close(self) {
            return true;
        }
        if crate::screens::to_try::close(self) {
            return true;
        }
        if let Some(dialog) = &self.close_task {
            if !dialog.busy {
                self.close_task = None;
            }
            return true;
        }
        if let Some(dialog) = &self.remove_project {
            if !dialog.busy {
                self.remove_project = None;
            }
            return true;
        }
        if prepare::dialog::close(self) {
            return true;
        }
        if matches!(self.route, Route::Agents) && agents::close_dialog(self)
            || matches!(self.route, Route::Orchestrations) && orchestrations::close_dialog(self)
            || settings::close_dialog(self, cx)
            || crate::screens::accounts::close_dialog(self)
            || crate::screens::machines::close_dialog(self)
            || self.launch.take().is_some()
        {
            return true;
        }
        if crate::screens::project_sheet::close(self, cx) {
            return true;
        }
        // What a page opens in itself.
        if agent_review::close(self) {
            return true;
        }
        if chats::close_dialog(self) {
            return true;
        }
        if matches!(self.route, Route::Chats) && self.chats.close_drawer() {
            return true;
        }
        if matches!(self.route, Route::Thread) && thread::close_passage(self) {
            return true;
        }
        if matches!(self.route, Route::Board) && self.board.close_preview() {
            return true;
        }
        std::mem::take(&mut self.review.confirm_rollback) || tree::close(self)
    }

    /// Puts the keyboard on `to`, or on the shell itself.
    pub(crate) fn take_focus(&self, to: Option<FocusHandle>, window: &mut Window, cx: &mut App) {
        to.unwrap_or_else(|| self.focus.clone()).focus(window, cx);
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
}
