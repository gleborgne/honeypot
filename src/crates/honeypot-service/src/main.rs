//! Entry point of the HoneyPot service.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use honeypot_service::{FakeSetup, HarnessSetup, Service, ServiceConfig, resolve_root};
use honeypot_store::DataLayout;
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

    /// HoneyPot root folder (agents, orchestrations, projects). Default: the one saved in
    /// the machine settings (`settings.json` in the data folder).
    #[arg(long, env = "HONEYPOT_ROOT")]
    root: Option<PathBuf>,

    /// Dev option: also register the fake harness (`fake` agents), with an optional
    /// YAML scenario. Never a real LLM.
    #[arg(long, env = "HONEYPOT_FAKE_HARNESS", num_args = 0..=1, default_missing_value = "")]
    fake: Option<String>,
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
    honeypot_i18n::init_from_env();
    let Some((root, source)) = resolve_root(&layout, args.root)? else {
        anyhow::bail!(honeypot_i18n::t!("cli.serve.no_root"));
    };
    let mut config = ServiceConfig::new(layout, root);
    config.root_source = source;
    config.addr = SocketAddr::from((Ipv4Addr::LOCALHOST, args.port));
    if let Some(fake) = args.fake {
        let script =
            (!fake.is_empty() && fake != "1" && fake != "true").then(|| PathBuf::from(fake));
        config.harnesses = HarnessSetup::Real {
            fake: Some(FakeSetup { script }),
        };
    }
    Service::run(config).await
}
