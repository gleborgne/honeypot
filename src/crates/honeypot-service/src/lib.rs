//! HoneyPot central service (spec §3).
//!
//! Separate process: tasks keep running when the window of the desktop app is closed. A service
//! the app started stops when the person quits the app; one started apart goes on.
//! The desktop app, the CLI and the mobile web app are only clients of this API.
//!
//! Security (§12): authentication is mandatory, even on `localhost`.
//! The token lives in the app's data folder (`api-token`).

pub mod accounts;
pub mod api;
pub mod auth;
mod batches;
pub mod concierge;
pub mod config;
pub mod core;
mod delivered;
pub mod error;
mod file_count;
mod folder_marks;
mod landed;
pub mod mobile;
mod online;
mod orphans;
pub mod platform;
mod private_data;
mod pulls;
mod repeats;
mod roles;
pub mod sign_in;
pub mod task_concierge;
mod traced;
mod update_hold;
mod watch;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use axum::{Json, Router, middleware, routing::get};
use honeypot_store::MachineIdentity;
use honeypot_trace::Tracer;
use serde_json::json;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

pub use crate::config::{
    Clock, DEFAULT_PORT, FakeSetup, HarnessSetup, RootSource, ServiceConfig, SnapshotPolicy,
    resolve_root,
};
pub use crate::core::Core;
use crate::mobile::Phones;
use crate::sign_in::SignInDesk;
pub use crate::sign_in::SignInSetup;

/// State shared by all requests.
#[derive(Clone)]
pub struct AppState {
    pub core: Arc<Core>,
    pub api_token: Arc<str>,
    /// What the gateway of the phones uses instead: made at each start, never written, worth
    /// nothing once this service is gone.
    pub gateway_token: Arc<str>,
    /// Where the loaded root folder comes from (`GET /settings`).
    pub root_source: RootSource,
    pub sign_in: Arc<SignInDesk>,
    /// Who this machine is (`GET /info`).
    pub machine: Arc<MachineIdentity>,
    pub phones: Arc<Phones>,
}

pub fn router(state: AppState) -> Router {
    let api = api::routes().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_token,
    ));
    let api = if state.core.tracer.is_on() {
        api.route_layer(middleware::from_fn_with_state(
            state.core.tracer.clone(),
            traced::request,
        ))
    } else {
        api
    };

    Router::new()
        .route("/health", get(health))
        .nest("/api/v1", api)
        .with_state(state)
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

/// A started service: the engine is running and the API is listening.
pub struct RunningService {
    pub addr: SocketAddr,
    pub token: String,
    pub core: Arc<Core>,
    sign_in: Arc<SignInDesk>,
    phones: Arc<Phones>,
    server: JoinHandle<std::io::Result<()>>,
    /// Closes the API.
    stop_server: oneshot::Sender<()>,
    /// The commands of Git go to the traces of this service.
    _observing: Option<honeypot_git::Observing>,
}

impl RunningService {
    /// Waits for Ctrl+C, the stop signal of the system or a shutdown asked through the API (`POST /shutdown`, used by the
    /// desktop app to restart the service on another root folder).
    pub async fn wait_for_stop(&self) {
        let mut stop = self.core.subscribe_shutdown();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = terminated() => {}
            _ = stop.wait_for(|stopped| *stopped) => {}
        }
    }

    /// Stops accepting clients, closes the WebSockets, lets the processes of the agents end
    /// and writes the final snapshots. Running executions are left unfinished: they are
    /// marked interrupted at the next start (spec §14).
    pub async fn shutdown(self) -> anyhow::Result<()> {
        // While the runs are still there.
        update_hold::keep(&self.core).await;
        self.core.signal_shutdown();
        // The phones first: they are clients of the API. It keeps its port until they are gone, so
        // that no other program can take its place and be told their token.
        self.phones.stop().await;
        let _ = self.stop_server.send(());
        self.server.await.context("server task")??;
        tokio::join!(self.sign_in.cancel_all(), self.core.engine.shut_down());
        let core = Arc::clone(&self.core);
        tokio::task::spawn_blocking(move || {
            core.snapshot_all();
            core.tracer.flush();
        })
        .await
        .context("snapshot task")?;
        Ok(())
    }
}

/// `SIGTERM`: how systemd, launchd and `kill` ask a program to stop. Never ends elsewhere.
async fn terminated() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut stop) => {
                stop.recv().await;
                return;
            }
            Err(e) => tracing::warn!(error = %e, "cannot listen to SIGTERM"),
        }
    }
    std::future::pending().await
}

pub struct Service;

impl Service {
    /// Startup (spec §3): token, journals, projections, recovery, engine, API.
    pub async fn start(config: ServiceConfig) -> anyhow::Result<RunningService> {
        let ServiceConfig {
            layout,
            root,
            addr,
            harnesses,
            git_host,
            tickets,
            snapshots,
            watch_root,
            root_source,
            clock,
            time_zone,
            concierge_timings,
            sign_in,
            mobile,
            limits_every,
            pulls_every,
            traces,
        } = config;
        // First of all: with its port taken, another service runs, perhaps on this data folder. Its
        // token and its phones stay as they are.
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .with_context(|| format!("listening on {addr}"))?;
        let addr = listener.local_addr()?;
        let secured = layout.clone();
        tokio::task::spawn_blocking(move || private_data::secure(&secured))
            .await
            .context("the data folder")?;
        let token = auth::load_or_create_token(&layout.api_token_file())
            .context("reading the API token")?;
        let (tracer, observing) = if traces {
            traced::open(&layout)
        } else {
            (Tracer::off(), None)
        };
        let outside = core::Outside {
            logins: sign_in.logins.clone(),
            harnesses: harnesses.build()?,
            git_host,
            tickets,
            tracer,
        };

        // After the port: a second service on this data folder has already given up.
        let machine = {
            let layout = layout.clone();
            tokio::task::spawn_blocking(move || {
                MachineIdentity::load_or_create(&layout, platform::host_name)
            })
            .await
            .context("machine identity task")?
            .context("reading the identity of the machine")?
        };

        let core = {
            let layout = layout.clone();
            tokio::task::spawn_blocking(move || {
                Core::open(
                    layout,
                    root,
                    outside,
                    snapshots,
                    clock,
                    time_zone,
                    concierge_timings,
                )
            })
            .await
            .context("startup task")??
        };
        accounts::install(&core);
        api::install_run_host(&core);
        api::install_document_host(&core);
        api::install_task_host(&core);
        core.spawn_engine_listener();
        // Before anything can launch a run or answer a review.
        api::settle_points(&core);
        api::settle_answers(&core);
        api::settle_teams(&core);
        api::settle_reviews(&core);
        concierge::install(&core);
        task_concierge::restore(&core);
        batches::close_interrupted(&core).await;
        tokio::spawn(api::finish_deletions(Arc::clone(&core)));
        api::apply_machine_settings(&core);
        // Before the API answers: nobody sees these runs as interrupted.
        api::reopen_gates(&core).await;
        update_hold::go_on(&core).await;
        api::start_asked_reviews(&core);
        tokio::spawn(api::run_due_launches(Arc::clone(&core)));
        tokio::spawn(api::watch_stall_alerts(Arc::clone(&core)));
        tokio::spawn(file_count::count_open_tasks(Arc::clone(&core)));
        tokio::spawn(landed::follow(Arc::clone(&core)));
        tokio::spawn(batches::close_forgotten(Arc::clone(&core)));
        tokio::spawn(concierge::run_schedule(Arc::clone(&core)));
        tokio::spawn(accounts::keep_fresh(Arc::clone(&core), limits_every));
        tokio::spawn(repeats::follow(Arc::clone(&core)));
        tokio::spawn(pulls::follow(Arc::clone(&core), pulls_every));
        let sign_in = SignInDesk::new(Arc::clone(&core), sign_in);
        tokio::spawn(Arc::clone(&sign_in).watch());
        tokio::spawn(api::resume_signed_out_chats(Arc::clone(&core)));
        let warnings = tokio::task::spawn_blocking(platform::warnings)
            .await
            .context("platform checks")?;
        if warnings.contains(&platform::LONG_PATHS_DISABLED) {
            tracing::warn!(
                "Windows long paths are disabled (LongPathsEnabled is not 1): tools run by \
                 agents may fail on paths longer than 260 characters"
            );
        }
        if watch_root && let Err(e) = watch::watch_root(&core) {
            tracing::warn!(error = %e, "cannot watch the root folder (use POST /api/v1/catalog/reload)");
        }

        let gateway_token = honeypot_store::secret::token().context("the token of the phones")?;
        let phones = Phones::new(Arc::clone(&core), mobile, addr, &gateway_token);
        let state = AppState {
            core: Arc::clone(&core),
            api_token: Arc::from(token.as_str()),
            gateway_token: Arc::from(gateway_token),
            root_source,
            sign_in: Arc::clone(&sign_in),
            machine: Arc::new(machine),
            phones: Arc::clone(&phones),
        };
        let (stop_server, stop) = oneshot::channel();
        let server = tokio::spawn(async move {
            axum::serve(listener, router(state))
                .with_graceful_shutdown(async move {
                    if stop.await.is_err() {
                        // Nobody holds the service any more: the API lives as long as its runtime.
                        std::future::pending::<()>().await;
                    }
                })
                .await
        });
        tracing::info!(%addr, "local API ready");
        tokio::spawn(Arc::clone(&phones).follow());
        Ok(RunningService {
            addr,
            token,
            core,
            sign_in,
            phones,
            server,
            stop_server,
            _observing: observing,
        })
    }

    /// Runs until Ctrl+C or `POST /api/v1/shutdown`, then shuts down cleanly.
    pub async fn run(config: ServiceConfig) -> anyhow::Result<()> {
        let service = Self::start(config).await?;
        service.wait_for_stop().await;
        tracing::info!("shutdown requested");
        service.shutdown().await
    }
}
