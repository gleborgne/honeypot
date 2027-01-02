//! The `honeypot` command.
//!
//! Clap help text stays in English; everything printed at run time goes through
//! `honeypot-i18n` (language: `--lang`, then `HONEYPOT_LANG`, then the system locale).
//! Except for `serve`, `init`, `validate`, `schema`, `paths`, `traces` and `apply-update`, every command is a client of
//! the local service (`honeypot serve`).

mod args;
mod client;
mod inbox;
mod local;
mod prefix;
mod projects;
mod resolve;
mod status;
mod task_close;
mod task_show;
mod tasks;
mod traces;
mod watch;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, anyhow};
use clap::Parser;
use honeypot_config::schema;
use honeypot_i18n::t;
use honeypot_store::DataLayout;
use honeypot_update::install::{Order, apply};
use serde_json::{Value, json};

use crate::args::{Cli, Command};
use crate::client::Client;
use crate::inbox::inbox;
use crate::local::{init, run_validate, serve};
use crate::projects::projects;
use crate::resolve::{resolve_execution, resolve_request};
use crate::status::status;
use crate::tasks::{run, task, tasks};
use crate::watch::Style;

fn layout_of(data_dir: Option<PathBuf>) -> anyhow::Result<DataLayout> {
    match data_dir {
        Some(dir) => Ok(DataLayout::new(dir)),
        None => DataLayout::default_location().with_context(|| t!("cli.error.no_data_dir")),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<ExitCode> {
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
            let layout = layout_of(cli.data_dir)?;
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
        Command::ApplyUpdate {
            folder,
            installer,
            sha256,
            app,
            wait,
        } => {
            let order = Order {
                folder,
                installer,
                sha256,
                app,
                wait,
            };
            // Nobody reads this output: the app says what went wrong when it opens.
            Ok(match apply(&order) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            })
        }
        Command::Init { path } => init(&layout_of(cli.data_dir)?, &path),
        Command::Traces(args) => {
            traces::traces(&layout_of(cli.data_dir)?, &args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Serve { root, fake, traces } => {
            let traces = traces.unwrap_or(cfg!(debug_assertions));
            serve(layout_of(cli.data_dir)?, cli.port, root, fake, traces).await?;
            Ok(ExitCode::SUCCESS)
        }
        command => {
            let client = Client::new(&layout_of(cli.data_dir)?, cli.port)?;
            run_client_command(&client, command).await?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn items<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

async fn run_client_command(client: &Client, command: Command) -> anyhow::Result<()> {
    let style = Style::detect();
    match command {
        Command::Status => status(client).await,
        Command::Projects { action } => projects(client, action).await,
        Command::Tasks { project, closed } => tasks(client, project, closed, style).await,
        Command::Task { action } => task(client, action, style).await,
        Command::Run(args) => run(client, args, style).await,
        Command::Inbox => inbox(client, style).await,
        Command::Answer(args) => {
            let body = args
                .body()
                .ok_or_else(|| anyhow!(t!("cli.error.no_answer")))?;
            let request = resolve_request(client, &args.request).await?;
            client
                .post(&format!("/inbox/{request}/answer"), body)
                .await?;
            println!("{}", t!("cli.answer.sent"));
            Ok(())
        }
        Command::Watch { execution, from } => {
            let execution = resolve_execution(client, &execution).await?;
            watch::watch(client, &execution, from).await
        }
        Command::Cancel { execution } => {
            let execution = resolve_execution(client, &execution).await?;
            client
                .post(&format!("/executions/{execution}/cancel"), json!({}))
                .await?;
            println!("{}", t!("cli.cancel.done", id = execution));
            Ok(())
        }
        Command::Validate { .. }
        | Command::Schema { .. }
        | Command::Paths
        | Command::ApplyUpdate { .. }
        | Command::Init { .. }
        | Command::Traces(_)
        | Command::Serve { .. } => Ok(()),
    }
}
