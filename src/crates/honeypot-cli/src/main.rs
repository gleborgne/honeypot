//! The `honeypot` command.
//!
//! Clap help text stays in English; everything printed at run time goes through
//! `honeypot-i18n` (language: `--lang`, then `HONEYPOT_LANG`, then the system locale).

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use honeypot_config::{Severity, load_root, schema, validate::validate};
use honeypot_i18n::t;
use honeypot_store::DataLayout;

#[derive(Debug, Parser)]
#[command(
    name = "honeypot",
    version,
    about = "Orchestrator of coding LLM agents"
)]
struct Cli {
    /// Output language (default: HONEYPOT_LANG, then the system locale, then en).
    #[arg(long, global = true, value_parser = ["en", "fr"])]
    lang: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Checks the root folder: schema, recursion, `goto`, artifacts.
    Validate {
        /// HoneyPot root folder.
        #[arg(long, env = "HONEYPOT_ROOT")]
        root: PathBuf,
    },
    /// Writes the JSON schemas of the YAML files (editor autocompletion).
    Schema {
        /// Destination folder.
        #[arg(long, default_value = "schemas")]
        out: PathBuf,
    },
    /// Prints the folders used by HoneyPot.
    Paths,
}

fn main() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    honeypot_i18n::init_from_env();
    if let Some(lang) = &cli.lang {
        honeypot_i18n::set_locale(lang);
    }

    match cli.command {
        Command::Validate { root } => Ok(run_validate(root)),
        Command::Schema { out } => {
            std::fs::create_dir_all(&out)
                .with_context(|| t!("cli.error.create_dir", path = out.display()))?;
            for (name, value) in schema::all() {
                let path = out.join(name);
                std::fs::write(&path, schema::render(&value))
                    .with_context(|| t!("cli.error.write_file", path = path.display()))?;
                println!("{}", path.display());
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Paths => {
            let layout =
                DataLayout::default_location().with_context(|| t!("cli.error.no_data_dir"))?;
            println!("{}", t!("cli.paths.data", path = layout.root().display()));
            println!(
                "{}",
                t!(
                    "cli.paths.global_journal",
                    path = layout.global_events().display()
                )
            );
            println!(
                "{}",
                t!("cli.paths.sessions", path = layout.sessions_dir().display())
            );
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn run_validate(root: PathBuf) -> ExitCode {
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
