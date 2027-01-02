//! Commands that run without the service: `init`, `serve` and `validate`.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use honeypot_config::{ScaffoldError, Severity, load_root, scaffold_root, validate::validate};
use honeypot_i18n::t;
use honeypot_mobile::PhoneGates;
use honeypot_service::mobile::MobileSetup;
use honeypot_service::{FakeSetup, HarnessSetup, Service, ServiceConfig, resolve_root};
use honeypot_store::{DataLayout, MachineSettings};
use tracing_subscriber::EnvFilter;

/// `honeypot init <path>`: a new root folder, saved as the machine's one when none is set.
pub(super) fn init(layout: &DataLayout, path: &std::path::Path) -> anyhow::Result<ExitCode> {
    let root = std::path::absolute(path)
        .with_context(|| t!("cli.error.create_dir", path = path.display()))?;
    let written = match scaffold_root(&root) {
        Ok(written) => written,
        Err(ScaffoldError::Exists(file)) => {
            eprintln!("{}", t!("cli.init.exists", path = file.display()));
            return Ok(ExitCode::FAILURE);
        }
        Err(ScaffoldError::NotADirectory(file)) => {
            eprintln!("{}", t!("cli.init.not_a_folder", path = file.display()));
            return Ok(ExitCode::FAILURE);
        }
        Err(ScaffoldError::Io { path, source }) => {
            return Err(source).with_context(|| t!("cli.error.write_file", path = path.display()));
        }
    };
    println!(
        "{}",
        t!(
            "cli.init.created",
            path = root.display(),
            count = written.len()
        )
    );
    let mut settings = MachineSettings::load(layout)?;
    match &settings.root {
        None => {
            settings.root = Some(root);
            settings.save(layout)?;
            println!(
                "{}",
                t!("cli.init.saved", file = layout.settings_file().display())
            );
            println!("{}", t!("cli.init.next"));
        }
        Some(current) => {
            println!("{}", t!("cli.init.kept", path = current.display()));
            println!("{}", t!("cli.init.next_with_root", path = root.display()));
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(super) async fn serve(
    layout: DataLayout,
    port: u16,
    root: Option<PathBuf>,
    fake: Option<String>,
    traces: bool,
) -> anyhow::Result<()> {
    // The log of the service, only for who asks for it: `RUST_LOG=info`.
    if let Ok(filter) = EnvFilter::try_from_default_env() {
        tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(std::io::stderr)
            .init();
    }
    let Some((root, source)) = resolve_root(&layout, root)? else {
        anyhow::bail!(t!("cli.serve.no_root"));
    };
    let mut config = ServiceConfig::new(layout.clone(), root);
    config.root_source = source;
    config.traces = traces;
    config.addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    config.mobile = MobileSetup::with_gates(PhoneGates);
    if let Some(fake) = fake {
        let script = (!fake.is_empty()).then(|| PathBuf::from(fake));
        config.harnesses = HarnessSetup::Real {
            fake: Some(FakeSetup { script }),
        };
    }
    let service = Service::start(config).await?;
    println!(
        "{}",
        t!(
            "cli.serve.listening",
            addr = service.addr,
            data = layout.root().display()
        )
    );
    service.wait_for_stop().await;
    println!("{}", t!("cli.serve.stopping"));
    service.shutdown().await
}

pub(super) fn run_validate(root: PathBuf) -> ExitCode {
    let mut catalog = load_root(&root);
    validate(&mut catalog);

    for d in &catalog.diagnostics {
        eprintln!("{d}");
    }
    let errors = catalog
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = catalog.diagnostics.len() - errors;

    println!(
        "{}",
        t!(
            "cli.validate.summary",
            agents = catalog.agents.len(),
            orchestrations = catalog.orchestrations.len(),
            projects = catalog.projects.len(),
            errors = errors,
            warnings = warnings,
        )
    );
    if errors > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
