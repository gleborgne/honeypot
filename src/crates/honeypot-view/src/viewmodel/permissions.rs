//! Permissions: what a request is about, and what a permission profile allows.

use honeypot_client::*;
use honeypot_config::model::PermissionRule;
use honeypot_core::FOLDER_GRANT;
use honeypot_i18n::{tr, trf};
use honeypot_permissions::commands::{self, Dialect};
use honeypot_permissions::folders::{self, Places};
use honeypot_permissions::{Category, categorize, learned_rules, risks};

use super::slashed;

/// A permission category of the policy (spec §5), as the engine sorts tool calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionCategory {
    EditFiles,
    RunCommands,
    Network,
    DeleteFiles,
    GitPush,
}

impl From<Category> for PermissionCategory {
    fn from(category: Category) -> Self {
        match category {
            Category::EditFiles => Self::EditFiles,
            Category::RunCommands => Self::RunCommands,
            Category::Network => Self::Network,
            Category::DeleteFiles => Self::DeleteFiles,
            Category::GitPush => Self::GitPush,
        }
    }
}

impl PermissionCategory {
    /// Field of the YAML policy.
    pub fn name(self) -> &'static str {
        match self {
            Self::EditFiles => "edit_files",
            Self::RunCommands => "run_commands",
            Self::Network => "network",
            Self::DeleteFiles => "delete_files",
            Self::GitPush => "git_push",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::EditFiles => "ui.permission.category.edit_files",
            Self::RunCommands => "ui.permission.category.run_commands",
            Self::Network => "ui.permission.category.network",
            Self::DeleteFiles => "ui.permission.category.delete_files",
            Self::GitPush => "ui.permission.category.git_push",
        }
    }

    /// Deleting files and pushing cannot be undone by a checkpoint.
    pub fn irreversible(self) -> bool {
        matches!(self, Self::DeleteFiles | Self::GitPush)
    }
}

/// One command of the line an agent wants to run, as the card lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandStep {
    /// What the agent wrote; `| ` in front when the command before feeds it.
    pub text: String,
    /// It only reads: it never needs a permission.
    pub reads_only: bool,
    /// Always shown: it needs the permission, or says where or on what such a command works.
    pub kept: bool,
}

/// What an "Always" answer stops asking for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Always {
    /// These commands, files or addresses.
    These(Vec<String>),
    /// The whole line, word for word.
    #[default]
    WholeLine,
    /// Everything of this kind.
    Kind(PermissionCategory),
    /// An unknown tool, whatever it is given.
    Tool(String),
}

/// What a permission request is about, derived only from the tool call the service sent.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PermissionFacts {
    pub categories: Vec<PermissionCategory>,
    /// The exact command, file or URL.
    pub target: Option<String>,
    /// The commands of the line, in order. Empty when it is not a command, or when the line
    /// cannot be read safely: `target` is then shown as it is.
    pub steps: Vec<CommandStep>,
    /// The folder the agent works in, when known.
    pub workdir: Option<String>,
    /// The file lies outside the working folder.
    pub outside: bool,
    /// A delete, a push, or work that is overwritten: a checkpoint cannot undo it.
    pub irreversible: bool,
    /// What the "Always" answers remember.
    pub always: Always,
    /// The folders "Always" may cover instead of the only file asked, nearest first. Empty when
    /// the file is in the working folder, or when it is not about a file.
    pub folders: Vec<String>,
}

impl PermissionFacts {
    /// What "Always" remembers once the human picked `folder`, or the file alone.
    pub fn always_in(&self, folder: Option<&str>) -> Always {
        match folder {
            Some(folder) => Always::These(vec![folders::pattern(folder)]),
            None => self.always.clone(),
        }
    }
}

/// The name of a folder "Always" may cover: its last part.
pub fn folder_label(folder: &str) -> String {
    let path = slashed(folder);
    let name = path.trim_end_matches('/').rsplit('/').next();
    trf(
        "ui.permission.always.folder",
        &[("folder", name.unwrap_or_default().to_owned())],
    )
}

/// True when `path` leaves `workdir`: it climbs with `..`, or it is absolute and not under it.
fn outside_of(path: &str, workdir: Option<&str>) -> bool {
    let p = slashed(path);
    if p.split('/').any(|part| part == "..") {
        return true;
    }
    let absolute = p.starts_with('/') || p.as_bytes().get(1) == Some(&b':');
    match workdir.map(slashed).filter(|w| !w.is_empty()) {
        Some(root) if absolute => {
            let (p, root) = (p.to_ascii_lowercase(), root.to_ascii_lowercase());
            p != root && !p.starts_with(&format!("{root}/"))
        }
        _ => false,
    }
}

/// The commands of a line. A command that only reads is kept in view when it matters to one
/// that does more: it changes the folder, or a pipe takes what it prints there.
fn command_steps(line: &str, dialect: Dialect) -> Vec<CommandStep> {
    let steps = commands::steps(line, dialect).unwrap_or_default();
    let mut out: Vec<CommandStep> = Vec::with_capacity(steps.len());
    // Read from the end: what matters depends on what comes after.
    let (mut acts_later, mut feeds) = (false, false);
    for step in steps.iter().rev() {
        let reads_only = commands::is_read_only(&step.words);
        let matters = !reads_only || feeds;
        acts_later |= !reads_only;
        out.push(CommandStep {
            text: if step.piped {
                format!("| {}", step.source)
            } else {
                step.source.clone()
            },
            reads_only,
            kept: matters || (acts_later && commands::changes_folder(&step.words)),
        });
        feeds = matters && step.piped;
    }
    out.reverse();
    out
}

/// The steps the closed card shows, and how many it holds back. One hidden step would take as
/// much room as the line that says so: it is shown.
pub fn folded_steps(steps: &[CommandStep]) -> (Vec<&CommandStep>, usize) {
    let kept: Vec<&CommandStep> = steps.iter().filter(|s| s.kept).collect();
    let hidden = steps.len() - kept.len();
    if kept.is_empty() || hidden < 2 {
        (steps.iter().collect(), 0)
    } else {
        (kept, hidden)
    }
}

/// Most lines and characters of one command in the closed card.
const CLIP_LINES: usize = 6;
const CLIP_CHARS: usize = 360;

/// The start of a long command, or `None` when it is short enough to show whole.
pub fn clipped(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().take(CLIP_LINES).collect();
    let start: String = lines.join("\n").chars().take(CLIP_CHARS).collect();
    (start.chars().count() < text.trim_end().chars().count()).then(|| format!("{start}…"))
}

/// "dev-1 wants to run:", said after what is asked.
pub fn wants_text(facts: &PermissionFacts, agent: &str, tool: &str) -> String {
    let key = match facts.categories.first() {
        _ if tool == FOLDER_GRANT => "ui.permission.wants.folder",
        Some(PermissionCategory::EditFiles) => "ui.permission.wants.edit",
        Some(PermissionCategory::Network) => "ui.permission.wants.network",
        Some(_) => "ui.inbox.permission.wants",
        None => "ui.permission.wants.tool",
    };
    trf(
        key,
        &[("agent", agent.to_owned()), ("tool", tool.to_owned())],
    )
}

/// What "Always" stops asking for, in one sentence. The commands themselves are left out: see
/// [`Always::These`].
pub fn always_text(always: &Always) -> String {
    match always {
        Always::These(_) => tr("ui.permission.always.these"),
        Always::WholeLine => tr("ui.permission.always.line"),
        Always::Kind(kind) => trf(
            "ui.permission.always.kind",
            &[("kind", tr(kind.label_key()))],
        ),
        Always::Tool(tool) => trf("ui.permission.always.tool", &[("tool", tool.clone())]),
    }
}

/// What the engine remembers after an "Always" ([`learned_rules`]), said for the human.
fn always_of(tool: &str, input: &serde_json::Value, facts: &PermissionFacts) -> Always {
    let rules = learned_rules(tool, input);
    let Some((category, rule)) = rules.first() else {
        return Always::Tool(tool.to_owned());
    };
    let PermissionRule::Patterns(patterns) = rule else {
        return Always::Kind((*category).into());
    };
    let whole = facts
        .target
        .as_ref()
        .is_some_and(|t| patterns == std::slice::from_ref(t));
    if whole && *category == Category::RunCommands && facts.steps.len() != 1 {
        Always::WholeLine
    } else {
        Always::These(patterns.clone())
    }
}

/// The facts of a permission request: its categories, exact target and commands, working
/// folder, the "outside the worktree" and "irreversible" hints and what "Always" would save.
/// Sorted by the engine's own rules (`honeypot-permissions`), so the card cannot differ.
pub fn permission_facts(
    tool: &str,
    input: &serde_json::Value,
    workdir: Option<&str>,
) -> PermissionFacts {
    let touches = categorize(tool, input);
    let mut facts = PermissionFacts {
        categories: touches.iter().map(|t| t.category.into()).collect(),
        target: touches.first().and_then(|t| t.subject.clone()),
        workdir: workdir.filter(|w| !w.is_empty()).map(str::to_owned),
        ..PermissionFacts::default()
    };
    match (facts.categories.first(), facts.target.as_deref()) {
        (Some(PermissionCategory::EditFiles), Some(path)) => {
            facts.outside = outside_of(path, workdir);
            if facts.outside || facts.workdir.is_none() {
                let places = Places::here(facts.workdir.as_deref());
                facts.folders = folders::offered(tool, input, &places);
            }
        }
        (Some(PermissionCategory::RunCommands), Some(line)) => {
            facts.steps = command_steps(line, Dialect::of_tool(tool));
        }
        _ => {}
    }
    facts.irreversible = facts.categories.iter().any(|c| c.irreversible())
        || (facts.categories.first() == Some(&PermissionCategory::RunCommands)
            && (facts.target.as_deref())
                .is_some_and(|line| risks::of_line(line, Dialect::of_tool(tool)).overwrites));
    facts.always = always_of(tool, input, &facts);
    facts
}

/// Lines (i18n keys) summarising what an agent with this permission profile may do.
pub fn permission_lines(profile: PermissionProfile) -> &'static [&'static str] {
    match profile {
        PermissionProfile::ReadOnly => &["ui.chats.perm.read_home", "ui.chats.perm.no_write"],
        PermissionProfile::ReadPlusTools => &[
            "ui.chats.perm.read_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_write",
        ],
        PermissionProfile::WriteWorktree => &[
            "ui.chats.perm.write_repos",
            "ui.chats.perm.read_home",
            "ui.chats.perm.ask_other",
        ],
        PermissionProfile::WriteHome => &[
            "ui.chats.perm.write_home",
            "ui.chats.perm.read_repos",
            "ui.chats.perm.ask_other",
        ],
    }
}

#[cfg(test)]
mod tests;
