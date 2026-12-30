//! The update of the app: it looks for a release, downloads it, lets the agents end their action,
//! then closes HoneyPot for the installer (`honeypot-update`). What it means for the person is in
//! `honeypot_view::app_update`, what they see in `screens/app_update.rs`.
//!
//! It lives as long as the app, not as its window: an update asked for goes on when the window is
//! closed. No UI here: the shell reads [`Updater::view`] when [`Updater::changes`] moves.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use honeypot_client::ServiceClient;
use honeypot_client::app_update::LastUpdate;
use honeypot_store::DataLayout;
use honeypot_ui::i18n::tr;
use honeypot_update::install::{self, Order, Outcome};
use honeypot_update::release::{self, Release};
use honeypot_update::{Package, install::note_attempt};
use honeypot_view::app_update::{AppUpdate, Ending, Offer, Stage, Way};
use jiff::Timestamp;

use crate::prefs;
use crate::service_process::{ServiceState, Supervisor};

pub mod demo;

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// After the start: the app first shows the work.
const FIRST_CHECK: Duration = Duration::from_secs(10);
const CHECK_EVERY: Duration = Duration::from_secs(4 * 3600);
/// Linux: whether a package replaced the program.
const LOOK_EVERY: Duration = Duration::from_secs(5);
/// Between two looks at the agents. Nothing works twice in a row: it is time.
const POLL: Duration = Duration::from_millis(700);
/// The person who wrote less than this ago is still writing.
const WRITES_FOR: Duration = Duration::from_secs(12);

#[derive(Clone)]
pub struct Updater(Arc<Inner>);

impl gpui_kit::Global for Updater {}

struct Inner {
    state: Mutex<AppUpdate>,
    changes: AtomicU64,
    /// `None`: a demo, nothing is really done.
    live: Option<Live>,
    /// Everything is ready: the app must close.
    quits: AtomicBool,
    cancelled: AtomicBool,
    /// The person does not want to wait for the agents.
    cuts: AtomicBool,
    wrote: Mutex<Option<Instant>>,
}

struct Live {
    package: Package,
    /// The updates folder.
    folder: PathBuf,
    client: Arc<dyn ServiceClient>,
    service: Supervisor,
    release: Mutex<Option<Release>>,
    /// A check, a download or an update is on its way: one at a time.
    busy: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The program of the app, even when a package just replaced it (Linux).
fn app_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.to_string_lossy();
    match path.strip_suffix(" (deleted)") {
        Some(path) => Some(path.into()),
        None => Some(exe),
    }
}

/// The page of the release that runs.
pub fn page_of(version: &str) -> String {
    format!("https://github.com/gleborgne/honeypot/releases/tag/v{version}")
}

impl Updater {
    fn new(state: AppUpdate, live: Option<Live>) -> Self {
        Self(Arc::new(Inner {
            state: Mutex::new(state),
            changes: AtomicU64::new(1),
            live,
            quits: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            cuts: AtomicBool::new(false),
            wrote: Mutex::new(None),
        }))
    }

    /// Only shows `state`.
    pub fn fixed(state: AppUpdate) -> Self {
        Self::new(state, None)
    }

    /// For the app of this machine. A copy no installer put there never looks for a release.
    pub fn start(
        client: Arc<dyn ServiceClient>,
        service: Supervisor,
        layout: Option<DataLayout>,
    ) -> Self {
        let package = app_path().as_deref().and_then(Package::of);
        let package = package.filter(|_| !service.is_attached());
        let (Some(package), Some(layout)) = (package, layout) else {
            return Self::fixed(AppUpdate::new(VERSION, Way::Never));
        };
        let way = match package {
            Package::WindowsSetup => Way::ByItself,
            Package::Deb => Way::ByCommand,
        };
        let state = AppUpdate {
            resume: prefs::update_resume(),
            ..AppUpdate::new(VERSION, way)
        };
        let live = Live {
            package,
            folder: layout.updates_dir(),
            client,
            service,
            release: Mutex::new(None),
            busy: AtomicBool::new(false),
        };
        let updater = Self::new(state, Some(live));
        let this = updater.clone();
        thread("honeypot-updates", move || this.follow());
        updater
    }

    pub fn view(&self) -> AppUpdate {
        lock(&self.0.state).clone()
    }

    /// Moves at each change of [`Self::view`].
    pub fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::SeqCst)
    }

    /// The service is stopped and the installer comes next: the app closes by itself.
    pub fn is_installing(&self) -> bool {
        self.0.live.is_some() && lock(&self.0.state).stage == Stage::Installing
    }

    /// The helper waits: the app must close now.
    pub fn quits(&self) -> bool {
        self.0.quits.load(Ordering::SeqCst)
    }

    fn change(&self, change: impl FnOnce(&mut AppUpdate)) {
        change(&mut lock(&self.0.state));
        self.0.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// The person is writing now: the app does not close under their hands.
    pub fn wrote(&self) {
        *lock(&self.0.wrote) = Some(Instant::now());
    }

    fn is_writing(&self) -> bool {
        lock(&self.0.wrote).is_some_and(|at| at.elapsed() < WRITES_FOR)
    }

    /// The whole life of the app: how the last update went, then a check from time to time.
    fn follow(&self) {
        let Some(live) = &self.0.live else {
            return;
        };
        if let Some(outcome) = install::take_outcome(&live.folder, VERSION) {
            self.tell_outcome(live, outcome);
        }
        std::thread::sleep(FIRST_CHECK);
        loop {
            self.check();
            let next = Instant::now() + CHECK_EVERY;
            while Instant::now() < next {
                std::thread::sleep(LOOK_EVERY);
                if install::is_replaced() {
                    let waits = matches!(self.view().stage, Stage::Waiting | Stage::Installing);
                    if !waits && self.view().stage != Stage::Installed {
                        self.change(|st| st.stage = Stage::Installed);
                    }
                }
            }
        }
    }

    fn tell_outcome(&self, live: &Live, outcome: Outcome) {
        // The runs come back with the service.
        let deadline = Instant::now() + Duration::from_secs(60);
        let last = loop {
            if matches!(live.service.state(), ServiceState::Running { .. })
                && let Ok(state) = live.client.hold_state()
            {
                break state.and_then(|state| state.last).unwrap_or_default();
            }
            if Instant::now() > deadline {
                break LastUpdate::default();
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        let ending = match outcome {
            Outcome::Updated { .. } => Ending::Updated,
            Outcome::Failed { detail, .. } => Ending::Failed { detail },
        };
        self.change(|st| st.ending = Some((ending, last)));
    }

    /// Runs `job` off the UI thread. When something is already on its way, `waits` says whether
    /// to go after it, or not at all.
    fn alone(&self, waits: bool, job: impl FnOnce(&Self, &Live) + Send + 'static) {
        let this = self.clone();
        thread("honeypot-update", move || {
            let Some(live) = &this.0.live else {
                return;
            };
            while live.busy.swap(true, Ordering::SeqCst) {
                if !waits {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            job(&this, live);
            live.busy.store(false, Ordering::SeqCst);
        });
    }

    /// Looks for a newer release, and downloads it when the person wants that.
    pub fn check(&self) {
        self.alone(false, |this, live| {
            if this.view().stage != Stage::Installed && this.find(live) && prefs::update_download()
            {
                this.download(live);
            }
        });
    }

    /// `true` when a newer release is known.
    fn find(&self, live: &Live) -> bool {
        self.change(|st| st.checking = true);
        let found = release::find(VERSION, live.package);
        let ready = match &found {
            Ok(Some(release)) => release::downloaded(release, &live.folder),
            _ => None,
        };
        self.change(|st| {
            st.checking = false;
            st.checked_at = Some(Timestamp::now());
            match &found {
                Ok(Some(release)) => {
                    st.problem = None;
                    st.offer = Some(offer_of(release));
                    st.stage = match &ready {
                        Some(file) => ready_stage(live.package, file),
                        None => Stage::Found,
                    };
                }
                Ok(None) => {
                    st.problem = None;
                    st.offer = None;
                    st.stage = Stage::Nothing;
                }
                // What was found before is still good.
                Err(e) => st.problem = Some(e.to_string()),
            }
        });
        if let Ok(release) = found {
            *lock(&live.release) = release;
        }
        lock(&live.release).is_some()
    }

    fn download(&self, live: &Live) -> Option<PathBuf> {
        let release = lock(&live.release).clone()?;
        let mut progress = |done, total| {
            self.change(|st| st.stage = Stage::Downloading { done, total });
        };
        match release::download(&release, &live.folder, &mut progress) {
            Ok(file) => {
                self.change(|st| {
                    st.problem = None;
                    st.stage = ready_stage(live.package, &file);
                });
                Some(file)
            }
            Err(e) => {
                self.change(|st| {
                    st.problem = Some(e.to_string());
                    st.stage = Stage::Found;
                });
                None
            }
        }
    }

    /// Who works now, for the words before the button.
    pub fn look(&self) {
        let this = self.clone();
        thread("honeypot-update-look", move || {
            if let Some(live) = &this.0.live
                && let Ok(hold) = live.client.hold_state()
            {
                this.change(|st| st.hold = hold);
            }
        });
    }

    /// The person wants the update: the agents end their action, then HoneyPot closes.
    pub fn begin(&self) {
        if self.0.live.is_none() {
            demo::begin(self);
            return;
        }
        if matches!(self.view().stage, Stage::Waiting | Stage::Installing) {
            return;
        }
        self.0.cancelled.store(false, Ordering::SeqCst);
        self.0.cuts.store(false, Ordering::SeqCst);
        // A download on its way ends first.
        self.alone(true, |this, live| {
            this.change(|st| st.ending = None);
            let installed = this.view().stage == Stage::Installed;
            if !installed {
                if lock(&live.release).is_none() && !this.find(live) {
                    return;
                }
                let Some(file) = this.download(live) else {
                    return;
                };
                // Linux: the person runs the command first.
                if live.package == Package::Deb {
                    return;
                }
                this.wait_then_install(live, Some(&file));
            } else {
                this.wait_then_install(live, None);
            }
        });
    }

    fn wait_then_install(&self, live: &Live, file: Option<&Path>) {
        let before = self.view().stage;
        self.change(|st| {
            st.hold = None;
            st.stage = Stage::Waiting;
        });
        let result = match self.wait_for_agents(live) {
            Ok(true) => self.close(live, file),
            Ok(false) => {
                let _ = live.client.release_work();
                self.change(|st| st.stage = before);
                return;
            }
            Err(problem) => Err(problem),
        };
        if let Err(detail) = result {
            // Whatever was held goes on.
            let _ = live.client.release_work();
            self.change(|st| {
                st.stage = before;
                st.ending = Some((Ending::Failed { detail }, LastUpdate::default()));
            });
        }
    }

    /// `false`: the person gave up. A service that does not run has nobody to wait for.
    fn wait_for_agents(&self, live: &Live) -> Result<bool, String> {
        let mut calm = 0;
        loop {
            if self.0.cancelled.load(Ordering::SeqCst) {
                return Ok(false);
            }
            match live.service.state() {
                ServiceState::Running { .. } => {}
                ServiceState::Connecting => {
                    std::thread::sleep(POLL);
                    continue;
                }
                ServiceState::NeedsRoot | ServiceState::Failed(_) => return Ok(true),
            }
            let resume = self.view().resume;
            let hold = match live.client.hold_state() {
                Ok(None) => return Err(tr("ui.update.failed.old_service").to_string()),
                // At first, and when the service started again meanwhile.
                Ok(Some(state)) if !state.held => live.client.hold_work(resume),
                Ok(Some(state)) => Ok(state),
                Err(e) => Err(e),
            };
            // No answer: the service says by its state whether it is gone.
            if let Ok(hold) = hold {
                calm = if hold.ready { calm + 1 } else { 0 };
                let writing = hold.ready && self.is_writing();
                self.change(|st| {
                    st.hold = Some(hold);
                    st.writing = writing;
                });
                if self.0.cuts.load(Ordering::SeqCst) || (calm >= 2 && !writing) {
                    return Ok(true);
                }
            }
            std::thread::sleep(POLL);
        }
    }

    /// Stops the service, starts what will install the release, and asks the app to close.
    fn close(&self, live: &Live, file: Option<&Path>) -> Result<(), String> {
        let app = app_path().ok_or_else(|| tr("ui.update.failed.no_program").to_string())?;
        let wanted = self.view().offer.map(|o| o.version).unwrap_or_default();
        self.change(|st| st.stage = Stage::Installing);
        if !live.service.stop_for_update() {
            live.service.start_again();
            return Err(tr("ui.update.failed.busy_service").to_string());
        }
        let go = || -> Result<(), String> {
            let said = |e: std::io::Error| e.to_string();
            note_attempt(&live.folder, VERSION, &wanted).map_err(said)?;
            let Some(file) = file else {
                return install::open_after_this(&app).map_err(said);
            };
            let program = app.with_file_name(format!("honeypot{}", std::env::consts::EXE_SUFFIX));
            if !program.is_file() {
                return Err(tr("ui.update.failed.no_program").to_string());
            }
            let release = lock(&live.release).clone();
            let order = Order {
                folder: live.folder.clone(),
                installer: file.to_owned(),
                sha256: release.map(|r| r.file.sha256).unwrap_or_default(),
                app: app.clone(),
                wait: std::process::id(),
            };
            install::start(&order, &program).map_err(said)
        };
        match go() {
            Ok(()) => {
                self.0.quits.store(true, Ordering::SeqCst);
                Ok(())
            }
            Err(e) => {
                let _ = install::take_outcome(&live.folder, VERSION);
                live.service.start_again();
                Err(e)
            }
        }
    }

    /// The agents are not waited for any more.
    pub fn cut(&self) {
        self.0.cuts.store(true, Ordering::SeqCst);
        if self.0.live.is_none() {
            self.change(|st| st.stage = Stage::Installing);
        }
    }

    /// No update after all: the work goes on.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        if self.0.live.is_none() {
            self.change(|st| st.stage = Stage::Ready { command: None });
        }
    }

    /// The band about the last update was read.
    pub fn dismiss(&self) {
        self.change(|st| st.ending = None);
    }

    pub fn set_resume(&self, on: bool) {
        prefs::set_update_resume(on);
        self.change(|st| st.resume = on);
        // The service was told when the wait began.
        let this = self.clone();
        thread("honeypot-update-resume", move || {
            if let Some(live) = &this.0.live
                && this.view().stage == Stage::Waiting
            {
                let _ = live.client.hold_work(on);
            }
        });
    }
}

fn thread(name: &str, job: impl FnOnce() + Send + 'static) {
    let started = std::thread::Builder::new().name(name.into()).spawn(job);
    if let Err(e) = started {
        eprintln!("honeypot-desktop: {name}: {e}");
    }
}

fn offer_of(release: &Release) -> Offer {
    Offer {
        version: release.version.clone(),
        news: release.news.clone(),
        page: release.page.clone(),
    }
}

fn ready_stage(package: Package, file: &Path) -> Stage {
    let command = (package == Package::Deb).then(|| {
        let path = file.display().to_string().replace('\'', r"'\''");
        format!("sudo apt install '{path}'")
    });
    Stage::Ready { command }
}
