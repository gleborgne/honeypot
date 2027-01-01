//! HoneyPot desktop app (GPUI). A thin layer: every screen asks a `ServiceClient` for data and
//! sends the user's decisions back. See README.md.
//!
//! ```text
//! honeypot-desktop [--mock] [--url http://127.0.0.1:7420] [--token <token>] [--lang fr|en] [--screen <name>]
//!                  [--task <id> [--execution <id>]] [--window <W>x<H>] [--theme system|light|dark] [--quiet]
//! ```
//!
//! `--quiet` is for the checks run on a hidden desktop (`quiet.rs`).
//!
//! Without `--mock`, the app connects to the local service, or starts it (`service_process.rs`).
//! With `--url`, it only connects: it never starts, restarts or stops that service.
//! With `--mock`, `--screen` also takes the start-up screens (`demo::STARTUP`):
//!
//! - First-launch guide: `onboarding` (the welcome page), `onboarding-tools-found`,
//!   `onboarding-tools-missing`, `onboarding-tools-checking`, `onboarding-tools-off` (no
//!   concierge), `onboarding-installing`, `onboarding-sign-in`, `onboarding-setup-failed`,
//!   `onboarding-root`, `onboarding-root-existing`, `onboarding-projects`,
//!   `onboarding-projects-none`, `onboarding-tastes`, `onboarding-ready`,
//!   `onboarding-ready-none` (no project), `onboarding-again` (opened from the settings).
//! - Connection failed: `connection-failed` (= `connection-failed-port`),
//!   `connection-failed-no-service`, `connection-failed-token`, `connection-failed-other`.
//! - Attached to another machine: `attached-unreachable`, `attached-key`, `attached-old-service`,
//!   `attached-old-app`, `attached-settings` (its settings).
//!
//! Mock-only demo screens, to review what a click opens (`demo.rs`, `screens/settings/demos.rs`):
//!
//! - Dialogs: `dialog-close-task` (the service did not answer), `dialog-close-task-report`,
//!   `dialog-approve-close-edits` (files changed by hand),
//!   `dialog-approve-close-moving` (they change 3 s after it opens), `dialog-approve-close-points` (a point
//!   is open), `dialog-launch`,
//!   `dialog-launch-blocked` (steps that cannot work), `dialog-launch-refused` (waits for
//!   another task, planned, refused once),
//!   `dialog-cancel-step`, `dialog-cancel-execution`, `dialog-rewind`, `dialog-force-rewind`,
//!   `dialog-review-rollback`, `dialog-remove-project`, `dialog-remove-project-busy`,
//!   `dialog-revoke-permission`, `dialog-unsaved-guard`, `dialog-unsaved-guard-agent`,
//!   `dialog-unsaved-guard-orch`, `dialog-catalog-new`, `dialog-catalog-new-agent`,
//!   `dialog-catalog-delete`, `dialog-catalog-delete-agent`.
//! - The first page of a task: `thread-logbook` (the cards of its batches, the last one open),
//!   `thread-logbook-edit` (its correction), `thread-finished`, `thread-quiet` (the concierge is
//!   off: only the words of the agent). `pull-request` (its text for a pull request),
//!   `pull-request-writing`, `pull-request-failed`.
//! - Board, each state: `board-cases` (one card of each kind), `board-told` (what the concierge
//!   tells; `board-story` is accepted too), `board-told-refused` (it has nothing left for today), `board-quiet` (nothing new), `board-finished` (filtered on what finished),
//!   `board-preview` (its card must be in view: scroll to it in a low window), `board-pinned`,
//!   `board-points` (the points to check of every task), `board-digest` (the summary, open),
//!   `board-cut`, `thread-cut` (the service no longer answers, for a few seconds).
//! - The Board as a list: `board-list`, `board-list-blocked` (filtered), `board-list-empty` (a filter
//!   that keeps nothing), `board-list-machines`.
//! - Board: `board` (the sample tasks; `home` and `kanban` are accepted too), `home-empty`
//!   (nothing waits for the user).
//! - Concierge (§17): `home-digest` (the Board when it is on), `home-digest-running`,
//!   `home-digest-none`, `home-digest-exhausted`, `home-digest-failed`, `home-digest-off`
//!   (nothing shown), `concierge-settings`, `concierge-settings-auto` (no agent file: HoneyPot chose),
//!   `concierge-settings-new` (no agent file, no AI ready),
//!   `concierge-settings-error` (an agent file that does not read).
//! - `new-task`: the dialog of a new task, over the Board; `dialog-new-task-paste` with a text
//!   and a screenshot in it; `new-task-blocked` with a recipe that cannot run to its end;
//!   `new-task-ticket` with the tickets to import.
//! - Menus: `menu-project` (the filter by group or project, open), `menu-links` (what a new
//!   task is linked to, open).
//! - Projects view: `tree`, `tree-open` (a project unfolded), `tree-menu`, `tree-menu-group`,
//!   `tree-move`, `tree-moved` (with the notice), `tree-compose`, `tree-naming`,
//!   `tree-search`, `tree-first` (no group yet).
//! - A folder of the computer (the one the app starts in): `drop-over` (held over the window),
//!   `drop-one`, `drop-many`, `drop-file` (nothing happens), `drop-task` (on the New task
//!   dialog), `drop-group-over`, `drop-group` (on a line of the Projects view).
//! - Settings › Phones: `phones`, `phones-off`, `phones-both`, `phones-confirm`, `phones-pairing`,
//!   `phones-pairing-lan`, `phones-paired`, `phones-expired`, `phones-revoke`, `phones-https-off`,
//!   `phones-missing`, `phones-stopped`, `phones-unavailable`.
//! - Settings › Dictation: `dictation`, `dictation-download`, `dictation-failed`, `dictation-ready`,
//!   `dictation-delete`, `dictation-own`, `dictation-refused`.
//! - Several machines: `machines`, `machines-add`, `machines-add-silent`, `machines-rename`,
//!   `machines-remove` (the page), `board-machines` (one of them is silent), `new-task-machines`,
//!   `new-task-machines-menu` (where a task goes), `new-task-machines-code`, `new-task-machines-branch`,
//!   `new-task-machines-refused`, `new-task-machines-repos` (the commit it starts from),
//!   `projects-machines`, `thread-machine`, `thread-machine-silent`.
//! - A document of a task: `document`, `document-passage` (its gestures), `document-write` (a
//!   question about the passage), `document-compare`, `document-old`, `document-edit`,
//!   `document-edit-conflict`, `document-notes`, `document-remarks` (three, not sent yet).
//! - Points of a task: `thread-points`, `thread-points-open` (one unfolded), `thread-points-redo`,
//!   `thread-points-drop`, `thread-points-send` (two ticked), `thread-points-ways` (its menu),
//!   `thread-points-handled`, `thread-points-private`, `thread-points-empty`; the quick note:
//!   `points-note` (on lines of code), `points-note-quick` (no place, no task).
//! - The team of a task: `team-proposal` (offered with the plan), `team-proposal-idle` (the same,
//!   nothing runs any more), `team` (at work), `team-three`
//!   (three agents in a file), `team-failed`,
//!   `team-supervisor` (the one that leads failed), `team-versions` (two versions of a file),
//!   `team-alone` (nobody leads: the human unites the file), `team-over` (its tab), `team-none`.
//! - The window of the shortcut that works outside the app (`--mock` only): `quick-note`,
//!   `quick-note-mine` (kept for oneself), `quick-note-empty`, `quick-note-pick`,
//!   `quick-note-failed`, `quick-note-done`; the note as a new task: `quick-note-task`,
//!   `quick-note-projects`, `quick-note-machines` (the projects of several machines),
//!   `quick-note-machine-away` (a project of a silent machine), `quick-note-created`,
//!   `quick-note-missing` (created, files missing); a note kept that comes back:
//!   `quick-note-task-gone`, `quick-note-project-gone`; `quick-note-sending` (on its way),
//!   `quick-note-unsaved` (the disk refuses it). That shortcut in the settings: `keys-off`,
//!   `keys-recording`, `keys-on`, `keys-refused`, `keys-taken`, `keys-inactive`,
//!   `keys-unavailable`.
//! - `banner`: the error banner with its detail; `board-closed`, `thread-closed`: a closed task.
//! - What only the human can try: `to-try`, `to-try-wrong` (answered lines, and the open field).
//! - Command palette: `palette`, `palette-search`, `palette-long`, `palette-none`,
//!   `palette-actions` (after a `>`), `palette-review` (the actions of a review). Filter of the
//!   tasks: `board-filter`, `board-filter-none`, `thread-filter`, `thread-filter-none`.
//! - The update of HoneyPot: `update-ready` (the chip of the header), `update-popover`,
//!   `update-waiting` (the agents end their action), `update-cut` (the question), `update-done`,
//!   `update-failed`, `update-settings`, `update-settings-download`, `update-settings-never` (a copy
//!   built by hand), `update-linux` (the command to run).
//! - `tooltips`: one tooltip of each kind drawn against the right edge (a capture cannot hover).
//! - Decisions: `task-waiting` (a task waiting for a permission, its card on top),
//!   `task-failed-fix` (a failed step with "Have the agents fix it"), `review-changes` (the
//!   agent reviewer asks for changes, the message field open).
//! - The code behind a review: `review-hand-edits` (files changed by hand while it waits),
//!   `review-shared-edits` (the same in the folder of the human), `review-moving` (they change 3 s
//!   after it opens), `review-again` (a second review), `review-again-gone` (its branch was
//!   rebased), `dialog-hand-edits` (an answer held back, because the edits were not seen).
//! - The review one request at a time: `review-guide`, `review-guide-redo` (a note written),
//!   `review-guide-corrections` (what leaves with them), `review-guide-approve` (a point is
//!   open), `review-guide-mixed` (code of two points), `review-guide-no-points`,
//!   `review-guide-again` (the second time), `review-guide-gone` (code lost, hand edits),
//!   `review-guide-changes` (the reviewing agent asks for changes), `review-guide-unsaved` (the
//!   first draft written is refused), `review-guide-held` (a draft long to keep holds the answer).
//! - One decision at a time: `queue` (the first one), `queue-permission`, `queue-question`,
//!   `queue-failure`, `queue-stopped` (what is on screen), `queue-sending`, `queue-failed`,
//!   `queue-elsewhere` (what became of the answer), `queue-new`, `queue-end`.
//! - A review by an agent: `agent-review-ask` (its window), `agent-review-fallback` (the model of
//!   the reviewer has no quota left), `agent-review-running`, `agent-review-done`,
//!   `agent-review-failed`, `agent-review-nothing` (no remark), `agent-review-handled` (what
//!   became of the remarks). The model of each role: `settings-roles`.
//! - Appearance: `appearance`, `appearance-themes` (two imported themes and a broken file).
//! - Project page: `project`, `project-yaml`, `project-learned` (scrolled to the learned
//!   permissions), `project-revoke`, `project-delete`, `project-delete-busy`, `project-guard`.
//! - The sheet of a project: `project-sheet` and `project-sheet-<page>` (`overview`, `talk`, `memory`, `pulls`, `planned`): the
//!   window over the Board; `project-sheet-empty…` for one with nothing yet;
//!   `project-sheet-new-repeat` and `project-sheet-new-fact` with their form open.
//!
//! The `dialog-*` names that open a settings or catalog screen are aliases of that screen's
//! demo (`dialog-revoke-permission` is `project-revoke`).
//!
//! `--background` opens no window, only the tray icon: how the app starts with the session.
//!
//! `--window 1280x760` sets the initial window size in logical pixels (dev aid, to capture the
//! screens at several sizes). Without it the window opens at 1360x860.

// The installed app is a window, without the black console window behind it. A debug build keeps
// the console, for its messages.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod appearance;
mod autostart;
mod badge;
mod code_colors;
mod conversation_commands;
mod demo;
mod dictation;
mod editor;
mod focus;
mod foreground;
mod frames;
mod global_keys;
mod harness_check;
mod harness_models;
mod identity;
mod instance;
mod machines;
mod notify;
mod opener;
mod prefs;
mod quiet;
mod reduced_motion;
mod screens;
mod service_process;
mod setup;
mod store;
mod task_windows;
mod tool_setup;
mod tray;
mod updates;
mod window_bar;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;

use app::{Route, Shell};
use honeypot_client::ServiceClient;
use honeypot_client::cache::CachedClient;
use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_client::mock::{MockAgentReview, MockClient, MockPhones, MockTeam};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme_library::ThemeLibrary;
use screens::thread::Leave;
use service_process::Supervisor;

/// What the windows need to build a shell. Lives as long as the process (the tray keeps it alive).
#[derive(Clone)]
struct Config {
    client: Arc<dyn ServiceClient>,
    route: Route,
    /// The task opened at start (`--task`), and one of its older executions (`--execution`).
    task: Option<(honeypot_core::TaskId, Option<honeypot_core::ExecutionId>)>,
    service: Supervisor,
    /// The first-launch guide goes on although the service runs (`--screen onboarding-ready`…).
    ready: bool,
    /// `--screen`, for the demos that put a screen in a given state.
    screen: Option<String>,
    /// Initial window size (`--window <W>x<H>`).
    window: Size<Pixels>,
}

impl Global for Config {}

/// The shell of the main window, asked before the app quits.
struct MainShell(WeakEntity<Shell>, AnyWindowHandle);

impl Global for MainShell {}

/// The main window, while it is open.
fn main_shell(cx: &App) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    let MainShell(shell, handle) = cx.try_global::<MainShell>()?;
    Some((*handle, shell.upgrade()?))
}

#[derive(Default)]
struct Args {
    mock: bool,
    url: Option<String>,
    token: Option<String>,
    lang: Option<String>,
    /// `--theme`: the look for this run, instead of the one this machine remembers.
    theme: Option<Appearance>,
    screen: Option<String>,
    task: Option<String>,
    execution: Option<String>,
    window: Option<(f32, f32)>,
    /// `--background`: started with the session, without a window.
    background: bool,
}

impl Args {
    /// Whether this run only shows the running app when there is one. Not a demo, nor a run asked
    /// for another service or a given screen.
    fn is_plain(&self) -> bool {
        !self.mock && self.url.is_none() && self.screen.is_none() && self.task.is_none()
    }
}

/// Parses `<W>x<H>` (e.g. `1280x760`) into a width and a height.
fn parse_window_size(value: &str) -> Option<(f32, f32)> {
    let (w, h) = value.split_once(['x', 'X'])?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    (w >= 400. && h >= 300.).then_some((w, h))
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--mock" => args.mock = true,
            "--quiet" => quiet::turn_on(),
            autostart::BACKGROUND => args.background = true,
            "--url" => args.url = it.next(),
            "--token" => args.token = it.next(),
            "--lang" => args.lang = it.next(),
            "--theme" => match it.next().as_deref().and_then(Appearance::from_name) {
                Some(theme) => args.theme = Some(theme),
                None => eprintln!("honeypot-desktop: `--theme` expects system, light or dark"),
            },
            "--screen" => args.screen = it.next(),
            "--task" => args.task = it.next(),
            "--execution" => args.execution = it.next(),
            "--frames" => {
                if let Some(file) = it.next() {
                    frames::measure_into(file);
                }
            }
            "--frames-seen" => {
                if let Some(file) = it.next() {
                    frames::note_into(file);
                }
            }
            "--window" => match it.next().as_deref().and_then(parse_window_size) {
                Some(window) => args.window = Some(window),
                None => eprintln!("honeypot-desktop: `--window` expects <W>x<H>, e.g. 1280x760"),
            },
            other => eprintln!("honeypot-desktop: ignoring unknown argument `{other}`"),
        }
    }
    args
}

/// Opens the main window, or brings it to the front if it already exists.
fn show_window(cx: &mut App) {
    // Not the note window, which may be the only one open.
    if let Some(handle) = cx.try_global::<MainShell>().map(|main| main.1) {
        let shown = handle.update(cx, |_, window, _| window.activate_window());
        if shown.is_ok() {
            return;
        }
    }
    let config = cx.global::<Config>().clone();
    let bounds = Bounds::centered(None, config.window, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        app_id: Some(identity::WINDOW_APP_ID.to_owned()),
        ..window_bar::window_options()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(
                config.client.clone(),
                config.route.clone(),
                config.service.clone(),
                window,
                cx,
            );
            shell.startup.ready = config.ready;
            if let Some(screen) = config.screen.as_deref()
                && screens::settings::DEMOS.contains(&screen)
            {
                screens::settings::demo(&mut shell, screen, window, cx);
            }
            if let Some(screen) = config.screen.as_deref() {
                demo::apply(&mut shell, screen, window, cx);
                screens::project_sheet::demo(&mut shell, screen, window, cx);
            }
            if let Some((task, execution)) = &config.task {
                if execution.is_none() {
                    shell.open_task(task, window, cx);
                } else {
                    shell.open_details(task, screens::cockpit::Tab::Activity, window, cx);
                    shell.cockpit.life.viewing = execution.clone();
                    shell.cockpit.reload(&mut shell.store);
                }
            }
            shell
        })
    });
    match opened {
        Ok((handle, shell)) => {
            cx.set_global(MainShell(shell.downgrade(), handle));
            let _ = handle.update(cx, |_, window, cx| {
                appearance::follow(window, cx);
                window.on_window_should_close(cx, may_close_window);
            });
        }
        Err(error) => eprintln!("honeypot-desktop: cannot open the window: {error}"),
    }
    cx.activate(true);
}

/// The keys of the whole computer were pressed.
fn note_from_outside(cx: &mut App) {
    // They are being recorded in the settings: that is where they go.
    let recorded = main_shell(cx).is_some_and(|(_, shell)| {
        shell.update(cx, |shell, cx| {
            screens::shortcuts::pressed_outside(shell, cx)
        })
    });
    let running = matches!(
        cx.global::<Config>().service.state(),
        service_process::ServiceState::Running { .. }
    );
    if recorded {
        return;
    }
    if running {
        screens::points::open_window(cx.global::<Config>().client.clone(), cx);
    } else {
        // Nothing to note on yet, or no more: the app says why.
        show_window(cx);
    }
}

/// Whether this window can close now. When a command runs in one of its terminals, it asks first.
fn may_close_window(window: &mut Window, cx: &mut App) -> bool {
    // It closes by itself in a moment, with the app: closed now, the update would stop half-way.
    if cx.global::<updates::Updater>().is_installing() {
        return false;
    }
    let mut windows = task_windows::all(cx).into_iter();
    let shell = windows.find(|(handle, _)| *handle == window.window_handle());
    shell.is_none_or(|(_, shell)| {
        shell.update(cx, |shell, cx| {
            screens::thread::may_leave(shell, Leave::Window, cx)
                && (shell.is_main() || screens::thread::may_drop_files(shell, window, cx))
        })
    })
}

/// "Quit" of the tray: at once, unless a command runs in a terminal.
fn quit(service: &Supervisor, cx: &mut App) {
    // The app is about to quit, and to open again.
    if cx.global::<updates::Updater>().is_installing() {
        return;
    }
    // One question for the app, in the first window where a command runs.
    let asks = task_windows::all(cx).into_iter().find(|(_, shell)| {
        shell.update(cx, |shell, cx| {
            !screens::thread::may_leave(shell, Leave::App, cx)
        })
    });
    if let Some((handle, _)) = asks {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
    } else {
        // The service the app started stops with it, cleanly.
        service.shutdown_managed();
        cx.quit();
    }
}

/// Quits once the update only waits for that, whether the window is open or not.
fn close_for_update(updater: updates::Updater, cx: &mut App) {
    cx.spawn(async move |cx| {
        while !updater.quits() {
            let pause = Duration::from_millis(250);
            cx.background_executor().timer(pause).await;
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// The language: `--lang`, else the machine settings, else `HONEYPOT_LANG` and the system.
fn init_language(lang: Option<&str>) {
    honeypot_i18n::init_from_env();
    let saved = || {
        service_process::data_layout()
            .and_then(|layout| honeypot_store::MachineSettings::load(&layout).ok())
            .and_then(|settings| settings.language)
    };
    if let Some(lang) = lang.map(str::to_owned).or_else(saved) {
        honeypot_i18n::set_locale(&lang);
    }
}

fn main() {
    identity::declare();
    let mut args = parse_args();
    let instance = if args.is_plain() {
        let Some(instance) = instance::claim(!args.background) else {
            return;
        };
        Some(instance)
    } else {
        None
    };
    if args.mock || quiet::is_on() {
        autostart::keep_in_memory();
    }
    init_language(args.lang.as_deref());
    let (client, service, ready): (Arc<dyn ServiceClient>, Supervisor, bool) = if args.mock {
        let (state, ready) = demo::startup_service(args.screen.as_deref());
        let machine = demo::attached_machine(args.screen.as_deref());
        harness_check::set_fixed(demo::mock_harnesses(args.screen.as_deref()));
        tool_setup::set_fixed(demo::mock_setups(args.screen.as_deref()));
        harness_models::set_mock();
        screens::thread::set_demo_terminals();
        // Some screens need a demo in a given state (nothing waits, a review without verdict).
        args.screen = args.screen.map(|s| demo::canonical(&s).to_owned());
        screens::catalog_kit::set_demo(args.screen.clone());
        let mock = MockClient::new();
        prefs::keep_in_memory();
        let mock = match args.screen.as_deref() {
            Some("home-empty") => mock.without_waiting(),
            Some("board-cases") => mock.with_cases(),
            Some("board-40" | "board-list-40") => mock.with_many_tasks(40),
            Some("board-120" | "board-list-120") => mock.with_many_tasks(120),
            Some(name) if MockPhones::of_screen(name).is_some() => {
                mock.with_phones(MockPhones::of_screen(name).expect("just read"))
            }
            Some(name) if MockAgentReview::of_screen(name).is_some() => {
                mock.with_agent_review(MockAgentReview::of_screen(name).expect("just read"))
            }
            Some(name) if MockTeam::of_screen(name).is_some() => {
                mock.with_team(MockTeam::of_screen(name).expect("just read"))
            }
            Some("review-bare") => mock.without_verdict(),
            Some(
                "project-empty"
                | "onboarding-projects"
                | "onboarding-projects-none"
                | "onboarding-ready-none",
            ) => mock.without_projects(),
            Some(name) => match (
                honeypot_client::concierge::MockCase::of_screen(name),
                honeypot_client::mock::MockReview::of_screen(name),
                honeypot_client::mock::MockGuide::of_screen(name),
            ) {
                (Some(case), ..) => mock.with_concierge(case),
                (_, Some(case), _) => mock.with_review(case),
                (.., Some(case)) => mock.with_guide(case),
                _ => mock,
            },
            _ => mock,
        };
        let mock = if args
            .task
            .as_ref()
            .is_some_and(|id| id.starts_with("stands-"))
        {
            mock.with_request_stands()
        } else {
            mock
        };
        let mock = machines::demo::home(mock, args.screen.as_deref());
        (Arc::new(mock), Supervisor::fixed(state, machine), ready)
    } else {
        // Same discovery as the CLI. The supervisor connects to a running service or starts one.
        let address = ServiceAddress::discover(args.url.clone(), args.token.clone());
        eprintln!("honeypot-desktop: service {}", address.base_url);
        let service = if args.url.is_some() {
            Supervisor::attached(address.clone())
        } else {
            Supervisor::new(address.clone(), service_process::data_layout())
        };
        service.start();
        // Claude Code / Codex installed? PATH and `--version` only, in the background.
        harness_check::start();
        let client = Arc::new(CachedClient::new(Arc::new(HttpClient::new(address))));
        (client, service, false)
    };
    let updater = if args.mock {
        updates::demo::updater(args.screen.as_deref())
    } else {
        updates::Updater::start(
            client.clone(),
            service.clone(),
            service_process::data_layout(),
        )
    };
    // OS toasts for new inbox items and ended executions; independent of the window.
    if !quiet::is_on() {
        notify::spawn(&client, &client, notify::OsNotifier);
    }
    if args.mock {
        machines::demo::start(args.screen.as_deref());
    } else {
        machines::start(&client);
    }
    let route = args
        .screen
        .as_deref()
        .and_then(Route::from_name)
        .unwrap_or(Route::Board);
    let task = args.task.as_deref().map(|task| {
        (
            honeypot_core::TaskId::from(task),
            args.execution
                .as_deref()
                .map(honeypot_core::ExecutionId::from),
        )
    });
    let themes = match service_process::data_layout() {
        Some(layout) if !args.mock => ThemeLibrary::new(layout.themes_dir()),
        _ => appearance::mock_library(args.screen.as_deref()),
    };
    let mock = args.mock;
    let on_quit = service.clone();
    let screen = args.screen.clone();
    // `--screen quick-note…` opens the note window over the app, with the mock only.
    let demo_note = screen
        .clone()
        .filter(|name| mock && name.starts_with("quick-note"));
    let (width, height) = args.window.unwrap_or((1360., 860.));
    let window = size(px(width), px(height));

    // Explicit quit: closing the last window must NOT end the process, the tray keeps it alive.
    // Without a tray (quiet mode, some Linux desktops), closing the window ends the app.
    let has_tray = !quiet::is_on() && tray::is_shown(args.background);
    // Without its folder the app has nothing to do in the background: the guide opens. A check has
    // no tray icon, and stays without a window all the same.
    let hidden = args.background
        && (has_tray || quiet::is_on())
        && service_process::root_is_known(service_process::data_layout().as_ref());
    let quit_mode = if has_tray {
        QuitMode::Explicit
    } else {
        QuitMode::LastWindowClosed
    };
    gpui_kit::application()
        // The default component icons plus the Lucide icons the screens draw.
        .with_assets(honeypot_ui::components::AppAssets)
        .with_quit_mode(quit_mode)
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.on_app_quit(|_| {
                let _ = prefs::flush();
                async {}
            })
            .detach();
            honeypot_ui::fonts::register(cx);
            // The pictures of the mock screens must not depend on the system.
            let theme = args.theme.or(args.mock.then_some(Appearance::Light));
            appearance::start(theme.unwrap_or_else(prefs::appearance), themes, cx);
            if mock {
                cx.on_app_quit(|_| {
                    appearance::remove_mock_library();
                    async {}
                })
                .detach();
            }
            close_for_update(updater.clone(), cx);
            cx.set_global(updater);
            // Ctrl+N, Ctrl+1 … Ctrl+4, Esc, and the shortcuts of each screen.
            app::bind_keys(cx);
            cx.set_global(Config {
                client,
                route,
                task,
                service,
                ready,
                screen,
                window,
            });

            if let Some(instance) = instance {
                instance.on_opened_again(show_window, cx);
            }

            if !has_tray {
                cx.on_app_quit(move |_| {
                    on_quit.shutdown_managed();
                    async {}
                })
                .detach();
            } else {
                tray::start(show_window, move |cx| quit(&on_quit, cx), cx);
            }
            global_keys::start(mock, note_from_outside, cx);
            if !hidden {
                show_window(cx);
            }
            if let Some(screen) = demo_note.as_deref() {
                let client = cx.global::<Config>().client.clone();
                screens::points::demo_window(client, screen, cx);
            }
        });
}
