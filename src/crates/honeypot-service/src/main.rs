//! Entry point of the HoneyPot service.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Context;
use clap::Parser;
use honeypot_core::GlobalEvent;
use honeypot_service::{AppState, auth, router};
use honeypot_store::{DataLayout, EventLog};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "honeypot-service", version, about = "HoneyPot central service")]
struct Args {
    /// Listening port of the local API (always on 127.0.0.1).
    #[arg(long, env = "HONEYPOT_PORT", default_value_t = 7420)]
    port: u16,

    /// App data folder (default: %LOCALAPPDATA%\HoneyPot).
    #[arg(long, env = "HONEYPOT_DATA_DIR")]
    data_dir: Option<PathBuf>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let args = Args::parse();
    let layout = match args.data_dir {
        Some(dir) => DataLayout::new(dir),
        None => DataLayout::default_location().context("cannot find the user data folder")?,
    };
    tracing::info!(data_dir = %layout.root().display(), "starting");

    // Re-reads the global journal: checks it is readable before accepting clients.
    let (_global_log, events) = EventLog::<GlobalEvent>::open(layout.global_events())
        .context("reading the global journal")?;
    tracing::info!(events = events.len(), "global journal loaded");

    let token =
        auth::load_or_create_token(&layout.api_token_file()).context("reading the API token")?;

    let state = AppState {
        layout: Arc::new(layout),
        api_token: Arc::from(token),
    };

    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, args.port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("listening on {addr}"))?;
    tracing::info!(%addr, "local API ready");

    axum::serve(listener, router(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!("shutdown requested");
        })
        .await?;
    Ok(())
}
