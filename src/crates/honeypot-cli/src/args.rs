//! The command line: subcommands and their arguments.

use std::path::PathBuf;

use clap::{ArgGroup, Args, Parser, Subcommand};
use honeypot_service::DEFAULT_PORT;
use serde_json::{Value, json};

#[derive(Debug, Parser)]
#[command(
    name = "honeypot",
    version,
    about = "Orchestrator of coding LLM agents"
)]
pub(super) struct Cli {
    /// Output language (default: HONEYPOT_LANG, then the system locale, then en).
    #[arg(long, global = true, value_parser = ["en", "fr"])]
    pub(super) lang: Option<String>,

    /// Port of the local service.
    #[arg(long, global = true, env = "HONEYPOT_PORT", default_value_t = DEFAULT_PORT)]
    pub(super) port: u16,

    /// App data folder (default: the user data folder).
    #[arg(long, global = true, env = "HONEYPOT_DATA_DIR")]
    pub(super) data_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub(super) command: Command,
}

#[derive(Debug, Subcommand)]
pub(super) enum Command {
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
    /// Installs a downloaded release once the app is closed. Started by the app.
    #[command(hide = true)]
    ApplyUpdate {
        #[arg(long)]
        folder: PathBuf,
        #[arg(long)]
        installer: PathBuf,
        #[arg(long)]
        sha256: String,
        #[arg(long)]
        app: PathBuf,
        /// The process of the app.
        #[arg(long)]
        wait: u32,
    },
    /// Runs the local service in this terminal (Ctrl+C stops it cleanly).
    Serve {
        /// HoneyPot root folder (default: the one saved in the machine settings).
        #[arg(long, env = "HONEYPOT_ROOT")]
        root: Option<PathBuf>,
        /// Dev option: also register the fake harness, with an optional YAML scenario.
        #[arg(long, env = "HONEYPOT_FAKE_HARNESS", num_args = 0..=1, default_missing_value = "")]
        fake: Option<String>,
        /// Write the performance traces (default: only a debug build does).
        #[arg(long, env = "HONEYPOT_TRACES", value_name = "ON", num_args = 0..=1,
            default_missing_value = "true", value_parser = clap::builder::BoolishValueParser::new())]
        traces: Option<bool>,
    },
    /// Sums up the performance traces: time, tokens, upkeep of the summaries.
    Traces(TracesArgs),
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
pub(super) enum ProjectAction {
    /// Adds a project of the root folder (folder name under `projects/`).
    Add { id: String },
    /// Removes a project from the active list (its data is kept).
    Remove { id: String },
}

#[derive(Debug, Subcommand)]
pub(super) enum TaskAction {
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
pub(super) struct TracesArgs {
    /// Only this task (a part of its identifier). Git and the API belong to no task.
    #[arg(long)]
    pub(super) task: Option<String>,
    /// How many days back.
    #[arg(long, default_value_t = 1)]
    pub(super) days: u16,
    /// Show what happened in order, instead of the sums.
    #[arg(long, conflicts_with = "json")]
    pub(super) timeline: bool,
    /// Print the lines as they are, one JSON object each.
    #[arg(long)]
    pub(super) json: bool,
}

#[derive(Debug, Args)]
pub(super) struct RunArgs {
    /// Task identifier (a unique prefix is enough).
    pub(super) task: String,
    /// Orchestration to run.
    #[arg(long, short = 'o')]
    pub(super) orchestration: String,
    /// Where the agents work.
    #[arg(long, default_value = "worktree", value_parser = ["worktree", "current_branch"])]
    pub(super) mode: String,
    /// Repository of the project (repeatable; default: all of them).
    #[arg(long = "repo")]
    pub(super) repos: Vec<String>,
    /// Project of the task (default: found from the task identifier).
    #[arg(long)]
    pub(super) project: Option<String>,
}

/// Where an "always allow" answer is remembered (written into the root folder).
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
pub(super) enum AlwaysScope {
    /// The project's `project.yaml`, for every agent.
    Project,
    /// The agent's file, in every project that uses it.
    Agent,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("answer").multiple(false).args([
    "approve", "reject", "reply", "retry", "skip", "abort", "allow", "always", "deny",
])))]
pub(super) struct AnswerArgs {
    /// Request identifier (see `honeypot inbox`).
    pub(super) request: String,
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
    pub(super) fn body(&self) -> Option<Value> {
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
