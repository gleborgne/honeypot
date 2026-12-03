//! The `honeypot` command.
//!
//! Clap help text stays in English; everything printed at run time goes through
//! `honeypot-i18n` (language: `--lang`, then `HONEYPOT_LANG`, then the system locale).
//! Except for `serve`, `init`, `validate`, `schema` and `paths`, every command is a client of
//! the local service (`honeypot serve`).

mod client;
mod prefix;
mod task_close;
mod task_show;
mod watch;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, anyhow};
use clap::{ArgGroup, Args, Parser, Subcommand};
use honeypot_config::{
    ScaffoldError, Severity, load_root, scaffold_root, schema, validate::validate,
};
use honeypot_i18n::t;
use honeypot_service::{
    DEFAULT_PORT, FakeSetup, HarnessSetup, Service, ServiceConfig, resolve_root,
};
use honeypot_store::{DataLayout, MachineSettings};
use serde_json::{Value, json};

use crate::client::{Client, translate_or};
use crate::watch::Style;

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

    /// Port of the local service.
    #[arg(long, global = true, env = "HONEYPOT_PORT", default_value_t = DEFAULT_PORT)]
    port: u16,

    /// App data folder (default: the user data folder).
    #[arg(long, global = true, env = "HONEYPOT_DATA_DIR")]
    data_dir: Option<PathBuf>,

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
    /// Creates a new root folder (a chat agent, a dev agent, an example orchestration).
    /// It becomes the root folder of this machine when none is set yet.
    Init {
        /// Folder to create (it may exist; nothing in it is overwritten).
        path: PathBuf,
    },
    /// Runs the local service in this terminal (Ctrl+C stops it cleanly).
    Serve {
        /// HoneyPot root folder (default: the one saved in the machine settings).
        #[arg(long, env = "HONEYPOT_ROOT")]
        root: Option<PathBuf>,
        /// Dev option: also register the fake harness, with an optional YAML scenario.
        #[arg(long, env = "HONEYPOT_FAKE_HARNESS", num_args = 0..=1, default_missing_value = "")]
        fake: Option<String>,
    },
    /// Shows the state of the service.
    Status,
    /// Lists the projects, or adds / removes one.
    Projects {
        #[command(subcommand)]
        action: Option<ProjectAction>,
    },
    /// Lists the tasks by kanban column.
    Tasks {
        /// Only this project.
        #[arg(long)]
        project: Option<String>,
        /// Also list the closed tasks.
        #[arg(long)]
        closed: bool,
    },
    /// Creates or changes tasks.
    Task {
        #[command(subcommand)]
        action: TaskAction,
    },
    /// Starts an execution of a task.
    Run(RunArgs),
    /// Lists what waits for a human decision.
    Inbox,
    /// Answers a pending request of the inbox.
    Answer(AnswerArgs),
    /// Follows an execution live.
    Watch {
        /// Execution identifier.
        execution: String,
        /// Replay the journal from this sequence number (default: the beginning).
        #[arg(long, default_value_t = 1)]
        from: u64,
    },
    /// Cancels a running execution.
    Cancel {
        /// Execution identifier.
        execution: String,
    },
}

#[derive(Debug, Subcommand)]
enum ProjectAction {
    /// Adds a project of the root folder (folder name under `projects/`).
    Add { id: String },
    /// Removes a project from the active list (its data is kept).
    Remove { id: String },
}

#[derive(Debug, Subcommand)]
enum TaskAction {
    /// Creates a task.
    New {
        /// Title of the task.
        title: String,
        /// Project (optional when only one project was added).
        #[arg(long)]
        project: Option<String>,
        #[arg(long, default_value = "")]
        description: String,
        /// A success criterion (repeatable).
        #[arg(long = "criterion")]
        criteria: Vec<String>,
        /// Link to the ticket (GitHub, Azure DevOps).
        #[arg(long)]
        ticket: Option<String>,
    },
    /// Shows a task and its executions.
    Show {
        /// Task identifier (a unique prefix is enough).
        task: String,
        /// Project of the task (default: found from the task identifier).
        #[arg(long)]
        project: Option<String>,
    },
    /// Closes a finished task and frees its worktrees, checkpoints and merged branches.
    Close {
        /// Task identifier (a unique prefix is enough).
        task: String,
        /// Project of the task (default: found from the task identifier).
        #[arg(long)]
        project: Option<String>,
    },
    /// Reopens a closed task.
    Reopen {
        /// Task identifier (a unique prefix is enough).
        task: String,
        /// Project of the task (default: found from the task identifier).
        #[arg(long)]
        project: Option<String>,
    },
}

#[derive(Debug, Args)]
struct RunArgs {
    /// Task identifier (a unique prefix is enough).
    task: String,
    /// Orchestration to run.
    #[arg(long, short = 'o')]
    orchestration: String,
    /// Where the agents work.
    #[arg(long, default_value = "worktree", value_parser = ["worktree", "current_branch"])]
    mode: String,
    /// Repository of the project (repeatable; default: all of them).
    #[arg(long = "repo")]
    repos: Vec<String>,
    /// Project of the task (default: found from the task identifier).
    #[arg(long)]
    project: Option<String>,
}

/// Where an "always allow" answer is remembered (written into the root folder).
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum AlwaysScope {
    /// The project's `project.yaml`, for every agent.
    Project,
    /// The agent's file, in every project that uses it.
    Agent,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("answer").multiple(false).args([
    "approve", "reject", "reply", "retry", "skip", "abort", "allow", "always", "deny",
])))]
struct AnswerArgs {
    /// Request identifier (see `honeypot inbox`).
    request: String,
    /// Approve a review.
    #[arg(long)]
    approve: bool,
    /// Optional comment with --approve.
    #[arg(long, requires = "approve")]
    comment: Option<String>,
    /// Reject a review, with the feedback for the agent.
    #[arg(long, value_name = "FEEDBACK")]
    reject: Option<String>,
    /// Free-text answer to a question.
    #[arg(long, value_name = "TEXT")]
    reply: Option<String>,
    /// Run the step (or the loop) again.
    #[arg(long)]
    retry: bool,
    /// Skip the step.
    #[arg(long)]
    skip: bool,
    /// Stop the execution.
    #[arg(long)]
    abort: bool,
    /// Permission: allow this once.
    #[arg(long)]
    allow: bool,
    /// Permission: always allow, remembered for the project (default) or the agent.
    #[arg(long, value_name = "SCOPE", num_args = 0..=1, default_missing_value = "project")]
    always: Option<AlwaysScope>,
    /// Permission: deny.
    #[arg(long)]
    deny: bool,
}

impl AnswerArgs {
    fn body(&self) -> Option<Value> {
        if self.approve {
            Some(json!({ "kind": "approve", "comment": self.comment }))
        } else if let Some(feedback) = &self.reject {
            Some(json!({ "kind": "reject", "feedback": feedback }))
        } else if let Some(text) = &self.reply {
            Some(json!({ "kind": "reply", "text": text }))
        } else if self.retry {
            Some(json!({ "kind": "retry" }))
        } else if self.skip {
            Some(json!({ "kind": "skip" }))
        } else if self.abort {
            Some(json!({ "kind": "abort" }))
        } else if self.allow {
            Some(json!({ "decision": "allow_once" }))
        } else if let Some(scope) = self.always {
            Some(json!({ "decision": match scope {
                AlwaysScope::Project => "allow_always_project",
                AlwaysScope::Agent => "allow_always_agent",
            } }))
        } else if self.deny {
            Some(json!({ "decision": "deny" }))
        } else {
            None
        }
    }
}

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
        Command::Init { path } => init(&layout_of(cli.data_dir)?, &path),
        Command::Serve { root, fake } => {
            serve(layout_of(cli.data_dir)?, cli.port, root, fake).await?;
            Ok(ExitCode::SUCCESS)
        }
        command => {
            let client = Client::new(&layout_of(cli.data_dir)?, cli.port)?;
            run_client_command(&client, command).await?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// `honeypot init <path>`: a new root folder, saved as the machine's one when none is set.
fn init(layout: &DataLayout, path: &std::path::Path) -> anyhow::Result<ExitCode> {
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

async fn serve(
    layout: DataLayout,
    port: u16,
    root: Option<PathBuf>,
    fake: Option<String>,
) -> anyhow::Result<()> {
    let Some((root, source)) = resolve_root(&layout, root)? else {
        anyhow::bail!(t!("cli.serve.no_root"));
    };
    let mut config = ServiceConfig::new(layout.clone(), root);
    config.root_source = source;
    config.addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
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
        | Command::Init { .. }
        | Command::Serve { .. } => Ok(()),
    }
}

async fn status(client: &Client) -> anyhow::Result<()> {
    let status = client.get("/status").await?;
    println!(
        "{}",
        t!("cli.status.running", version = text(&status, "version"))
    );
    println!("{}", t!("cli.status.root", path = text(&status, "root")));
    println!(
        "{}",
        t!("cli.status.data", path = text(&status, "data_dir"))
    );
    println!(
        "{}",
        t!(
            "cli.status.projects",
            count = items(&status, "projects").len()
        )
    );
    println!(
        "{}",
        t!(
            "cli.status.live",
            count = items(&status, "live_executions").len()
        )
    );
    let diagnostics = status.get("diagnostics").unwrap_or(&Value::Null);
    println!(
        "{}",
        t!(
            "cli.status.diagnostics",
            errors = diagnostics
                .get("errors")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            warnings = diagnostics
                .get("warnings")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        )
    );
    let interrupted = status
        .get("startup")
        .map_or(0, |s| items(s, "interrupted").len());
    if interrupted > 0 {
        println!("{}", t!("cli.status.interrupted", count = interrupted));
    }
    // Host warnings: codes from the service, translated here.
    for code in items(&status, "warnings").iter().filter_map(Value::as_str) {
        println!(
            "{}",
            t!(
                "cli.status.warning",
                text = translate_or("cli.status.warnings", code)
            )
        );
    }
    Ok(())
}

async fn projects(client: &Client, action: Option<ProjectAction>) -> anyhow::Result<()> {
    match action {
        Some(ProjectAction::Add { id }) => {
            let reply = client.post("/projects", json!({ "id": id })).await?;
            let created = reply
                .get("created")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let key = if created {
                "cli.projects.added"
            } else {
                "cli.projects.already_added"
            };
            println!("{}", honeypot_i18n::translate(key, &[("id", id)]));
        }
        Some(ProjectAction::Remove { id }) => {
            client.delete(&format!("/projects/{id}")).await?;
            println!("{}", t!("cli.projects.removed", id = id));
        }
        None => {
            let list = client.get("/projects").await?;
            let list = list.as_array().cloned().unwrap_or_default();
            if list.is_empty() {
                println!("{}", t!("cli.projects.none"));
            }
            for p in &list {
                let added = p.get("added").and_then(Value::as_bool).unwrap_or(false);
                let in_catalog = p.get("in_catalog").and_then(Value::as_bool).unwrap_or(true);
                let state = match (added, in_catalog) {
                    (_, false) => t!("cli.projects.state_missing"),
                    (true, _) => t!("cli.projects.state_added"),
                    (false, _) => t!("cli.projects.state_available"),
                };
                println!(
                    "{}",
                    t!(
                        "cli.projects.line",
                        id = text(p, "id"),
                        state = state,
                        tasks = p.get("tasks").and_then(Value::as_u64).unwrap_or(0)
                    )
                );
            }
        }
    }
    Ok(())
}

/// The explicit project, or the only added one.
async fn pick_project(client: &Client, project: Option<String>) -> anyhow::Result<String> {
    if let Some(project) = project {
        return Ok(project);
    }
    let list = client.get("/projects").await?;
    let added: Vec<&str> = list
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|p| p.get("added").and_then(Value::as_bool).unwrap_or(false))
                .map(|p| text(p, "id"))
                .collect()
        })
        .unwrap_or_default();
    match added.as_slice() {
        [only] => Ok((*only).to_owned()),
        _ => Err(anyhow!(t!("cli.error.project_needed"))),
    }
}

fn kanban_path(project: Option<&str>) -> String {
    match project {
        Some(p) => format!("/projects/{p}/kanban"),
        None => "/kanban".to_owned(),
    }
}

async fn tasks(
    client: &Client,
    project: Option<String>,
    closed: bool,
    style: Style,
) -> anyhow::Result<()> {
    let mut path = kanban_path(project.as_deref());
    if closed {
        path.push_str("?include_closed=true");
    }
    let kanban = client.get(&path).await?;
    let mut any = false;
    let mut groups: Vec<(String, &[Value])> = items(&kanban, "columns")
        .iter()
        .map(|column| {
            (
                translate_or("cli.column", text(column, "column")),
                items(column, "tasks"),
            )
        })
        .collect();
    groups.push((t!("cli.tasks.closed"), items(&kanban, "closed")));
    for (name, tasks) in groups {
        if tasks.is_empty() {
            continue;
        }
        any = true;
        println!("{}", style.bold(&format!("{name} ({})", tasks.len())));
        for task in tasks {
            let blocked = if task
                .get("blocked")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                t!("cli.tasks.blocked")
            } else {
                String::new()
            };
            println!(
                "  {}  {}{}{}",
                style.dim(text(task, "id")),
                text(task, "title"),
                style.yellow(&blocked),
                if project.is_none() {
                    style.dim(&format!("  [{}]", text(task, "project")))
                } else {
                    String::new()
                }
            );
        }
    }
    if !any {
        println!("{}", t!("cli.tasks.none"));
    }
    Ok(())
}

async fn task(client: &Client, action: TaskAction, style: Style) -> anyhow::Result<()> {
    match action {
        TaskAction::New {
            title,
            project,
            description,
            criteria,
            ticket,
        } => {
            let project = pick_project(client, project).await?;
            let created = client
                .post(
                    &format!("/projects/{project}/tasks"),
                    json!({
                        "title": title,
                        "description": description,
                        "success_criteria": criteria,
                        "ticket_url": ticket,
                    }),
                )
                .await?;
            println!(
                "{}",
                t!(
                    "cli.task.created",
                    id = text(&created, "id"),
                    project = project
                )
            );
        }
        TaskAction::Show { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            let view = client
                .get(&format!("/projects/{project}/tasks/{id}"))
                .await?;
            for line in task_show::render(&view, style) {
                println!("{line}");
            }
            let attachments = client
                .get(&format!("/projects/{project}/tasks/{id}/attachments"))
                .await?;
            for line in task_show::render_attachments(&attachments, style) {
                println!("{line}");
            }
            if view.get("workstreams").is_some_and(|w| !w.is_null()) {
                let list = client
                    .get(&format!("/projects/{project}/tasks/{id}/workstreams"))
                    .await?;
                for line in task_show::render_workstreams(&list, style) {
                    println!("{line}");
                }
            }
        }
        TaskAction::Close { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            let report = client
                .post(&format!("/projects/{project}/tasks/{id}/close"), json!({}))
                .await?;
            for line in task_close::render(&report, style) {
                println!("{line}");
            }
        }
        TaskAction::Reopen { task, project } => {
            let (project, id) = resolve_task(client, &task, project.as_deref()).await?;
            client
                .post(&format!("/projects/{project}/tasks/{id}/reopen"), json!({}))
                .await?;
            println!("{}", t!("cli.task.reopened", id = id));
        }
    }
    Ok(())
}

async fn run(client: &Client, args: RunArgs, style: Style) -> anyhow::Result<()> {
    let (project, task) = resolve_task(client, &args.task, args.project.as_deref()).await?;
    let mut body = json!({ "orchestration": args.orchestration, "mode": args.mode });
    if !args.repos.is_empty() {
        body["repos"] = json!(args.repos);
    }
    let execution = client
        .post(
            &format!("/projects/{project}/tasks/{task}/executions"),
            body,
        )
        .await?;
    let status = text(&execution, "status");
    println!(
        "{}",
        style.status(
            status,
            &t!(
                "cli.run.started",
                id = text(&execution, "id"),
                status = translate_or("cli.exec_status", status)
            )
        )
    );
    Ok(())
}

/// Finds a task by identifier or unique identifier prefix in the global kanban, closed
/// tasks included.
async fn resolve_task(
    client: &Client,
    wanted: &str,
    project: Option<&str>,
) -> anyhow::Result<(String, String)> {
    let kanban = client
        .get(&format!("{}?include_closed=true", kanban_path(project)))
        .await?;
    let tasks: Vec<&Value> = items(&kanban, "columns")
        .iter()
        .flat_map(|column| items(column, "tasks"))
        .chain(items(&kanban, "closed"))
        .collect();
    match prefix::resolve(wanted, tasks.iter().map(|task| text(task, "id"))) {
        prefix::Resolved::One(id) => {
            let project = tasks
                .iter()
                .find(|task| text(task, "id") == id)
                .map(|task| text(task, "project").to_owned())
                .unwrap_or_default();
            Ok((project, id))
        }
        prefix::Resolved::None => Err(anyhow!(t!("cli.error.unknown_task", task = wanted))),
        prefix::Resolved::Ambiguous(_) => {
            Err(anyhow!(t!("cli.error.ambiguous_task", task = wanted)))
        }
    }
}

/// Finds a pending request by identifier or unique prefix in the inbox.
async fn resolve_request(client: &Client, wanted: &str) -> anyhow::Result<String> {
    let inbox = client.get("/inbox").await?;
    let ids = items(&inbox, "items").iter().map(|i| text(i, "request"));
    match prefix::resolve(wanted, ids) {
        prefix::Resolved::One(id) => Ok(id),
        prefix::Resolved::None => Err(anyhow!(t!("api.error.unknown_request"))),
        prefix::Resolved::Ambiguous(ids) => Err(anyhow!(t!(
            "cli.error.ambiguous_request",
            request = wanted,
            matches = ids.join(", ")
        ))),
    }
}

/// Finds an execution by identifier or unique prefix among the latest execution of each
/// task and the live executions. An unknown value is passed through: the service answers.
async fn resolve_execution(client: &Client, wanted: &str) -> anyhow::Result<String> {
    let kanban = client.get("/kanban").await?;
    let status = client.get("/status").await?;
    let mut ids: Vec<&str> = Vec::new();
    for column in items(&kanban, "columns") {
        for task in items(column, "tasks") {
            ids.push(text(task, "latest_execution"));
        }
    }
    ids.extend(
        items(&status, "live_executions")
            .iter()
            .filter_map(Value::as_str),
    );
    ids.retain(|id| !id.is_empty());
    match prefix::resolve(wanted, ids) {
        prefix::Resolved::One(id) => Ok(id),
        prefix::Resolved::None => Ok(wanted.to_owned()),
        prefix::Resolved::Ambiguous(ids) => Err(anyhow!(t!(
            "cli.error.ambiguous_execution",
            execution = wanted,
            matches = ids.join(", ")
        ))),
    }
}

async fn inbox(client: &Client, style: Style) -> anyhow::Result<()> {
    let inbox = client.get("/inbox").await?;
    let pending = items(&inbox, "items");
    let proposals = items(&inbox, "proposals");
    if pending.is_empty() && proposals.is_empty() {
        println!("{}", t!("cli.inbox.empty"));
        return Ok(());
    }
    for item in pending {
        let title = match text(item, "task_title") {
            "" => text(item, "task"),
            title => title,
        };
        println!(
            "{}",
            style.magenta_bold(&t!(
                "cli.inbox.item",
                request = text(item, "request"),
                kind = text(item, "kind"),
                project = text(item, "project"),
                task = title
            ))
        );
        if text(item, "kind") == "permission" {
            println!(
                "  {}",
                t!(
                    "cli.inbox.permission",
                    agent = text(item, "agent"),
                    tool = text(item, "tool")
                )
            );
        } else {
            for line in text(item, "prompt").lines() {
                println!("  {line}");
            }
        }
        println!(
            "  {}",
            style.dim(&format!("execution {}", text(item, "execution")))
        );
    }
    for proposal in proposals {
        let title = proposal.get("proposal").map_or("", |p| text(p, "title"));
        println!(
            "{}",
            style.cyan(&t!(
                "cli.inbox.proposal",
                id = text(proposal, "id"),
                project = text(proposal, "project"),
                title = title
            ))
        );
    }
    Ok(())
}
