//! The actions behind the `>` of the search (`Ctrl+K`): what can be done on the open task, then
//! what can be done anywhere. The buttons of the screens offer the same ones; what asks for a
//! confirmation there asks for it here too.

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, TaskPlace};
use honeypot_i18n::{tr, trf, trn};

use crate::appearance::Appearance;
use crate::quick_open::rank;
use crate::row_actions::{RowAction, SNOOZE_HOURS, row_actions};
use crate::style::AppIcon;
use crate::viewmodel::{Choice, decision_choices};

/// A page of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Board,
    Thread,
    Projects,
    Settings,
    Agents,
    Roles,
    Orchestrations,
    Chats,
    Accounts,
    Machine,
    Shortcuts,
    Appearance,
    Concierge,
}

impl Page {
    pub const ALL: [Self; 13] = [
        Self::Board,
        Self::Thread,
        Self::Projects,
        Self::Settings,
        Self::Agents,
        Self::Roles,
        Self::Orchestrations,
        Self::Chats,
        Self::Accounts,
        Self::Machine,
        Self::Shortcuts,
        Self::Appearance,
        Self::Concierge,
    ];
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// An answer to the review or to the plan that waits.
    Answer(Choice),
    Row(RowAction),
    /// Puts the task aside for this many hours.
    Snooze(u32),
    AddPoint,
    /// The folder where the task works.
    Ide(String),
    Terminal(String),
    /// Takes the filters of the tasks off.
    ClearFilters,
    /// Goes through the requests of this many tasks, one by one.
    StartQueue(usize),
    NewTask,
    Theme(Appearance),
    Go(Page),
}

impl Command {
    /// Only opens or shows something. The others act, some of them at once.
    pub fn only_opens(&self) -> bool {
        match self {
            Self::Answer(choice) => matches!(choice, Choice::OpenReview | Choice::ReadResult),
            // Both open the choice of who does the work.
            Self::Row(action) => matches!(action, RowAction::Launch | RowAction::Relaunch),
            _ => true,
        }
    }

    pub fn icon(&self) -> AppIcon {
        match self {
            Self::Answer(Choice::OpenReview) => AppIcon::Diff,
            Self::Answer(Choice::ReadResult) => AppIcon::FileRead,
            Self::Answer(Choice::PlanChanges) => AppIcon::Edit,
            Self::Answer(_) => AppIcon::Check,
            Self::Row(RowAction::Launch | RowAction::Resume) => AppIcon::Play,
            Self::Row(RowAction::Relaunch) => AppIcon::Relaunch,
            Self::Row(RowAction::Pause) => AppIcon::Pause,
            Self::Row(RowAction::Close) => AppIcon::Archive,
            Self::Row(RowAction::Reopen) => AppIcon::Reopen,
            Self::Row(RowAction::Snooze) | Self::Snooze(_) => AppIcon::Snooze,
            Self::Row(RowAction::Unsnooze) => AppIcon::WakeUp,
            Self::Row(RowAction::Pin) => AppIcon::Pin,
            Self::Row(RowAction::Unpin) => AppIcon::Unpin,
            Self::Row(RowAction::Delete) => AppIcon::Trash,
            Self::AddPoint => AppIcon::AddPoint,
            Self::Ide(_) => AppIcon::Ide,
            Self::Terminal(_) => AppIcon::Terminal,
            Self::ClearFilters => AppIcon::Filter,
            Self::StartQueue(_) => AppIcon::Play,
            Self::NewTask => AppIcon::Plus,
            Self::Theme(_) => AppIcon::Appearance,
            Self::Go(page) => match page {
                Page::Board => AppIcon::NavBoard,
                Page::Thread => AppIcon::NavThread,
                Page::Projects => AppIcon::NavProjects,
                Page::Settings => AppIcon::Folder,
                Page::Agents => AppIcon::Agent,
                Page::Roles => AppIcon::Team,
                Page::Orchestrations => AppIcon::Workflow,
                Page::Chats => AppIcon::Chat,
                Page::Accounts => AppIcon::Accounts,
                Page::Machine => AppIcon::Machine,
                Page::Shortcuts => AppIcon::FormView,
                Page::Appearance => AppIcon::Appearance,
                Page::Concierge => AppIcon::Concierge,
            },
        }
    }

    /// The words of the buttons that do the same. An answer takes the words of its request,
    /// which the screen knows.
    pub fn label(&self) -> String {
        tr(match self {
            Self::Answer(_) => return String::new(),
            Self::Snooze(hours) => {
                let hours = trn("ui.snooze.hours", *hours);
                return trf("ui.snooze.for", &[("time", hours)]);
            }
            Self::StartQueue(tasks) => return trn("ui.board.queue", *tasks),
            Self::Row(action) => match action {
                RowAction::Launch => "ui.board.act.launch",
                RowAction::Resume => "ui.lifecycle.action.resume",
                RowAction::Pause => "ui.calm.steer.pause",
                RowAction::Relaunch => "ui.lifecycle.action.relaunch",
                RowAction::Close => "ui.close_task.button",
                RowAction::Reopen => "ui.icons.reopen",
                RowAction::Snooze => "ui.icons.snooze",
                RowAction::Unsnooze => "ui.icons.unsnooze",
                RowAction::Pin => "ui.icons.pin_task",
                RowAction::Unpin => "ui.icons.unpin_task",
                RowAction::Delete => "ui.delete_task.button",
            },
            Self::AddPoint => "ui.points.add",
            Self::Ide(_) => "ui.lifecycle.action.open_ide",
            Self::Terminal(_) => "ui.lifecycle.action.open_terminal",
            Self::ClearFilters => "ui.filter.clear_all",
            Self::NewTask => "ui.header.new_task",
            Self::Theme(Appearance::Light) => "ui.palette.theme.light",
            Self::Theme(Appearance::Dark) => "ui.palette.theme.dark",
            Self::Theme(_) => "ui.palette.theme.system",
            Self::Go(page) => match page {
                Page::Board => "ui.nav.board",
                Page::Thread => "ui.nav.thread",
                Page::Projects => "ui.nav.projects",
                Page::Settings => "ui.settings.tab.projects",
                Page::Agents => "ui.nav.agents",
                Page::Roles => "ui.roles.title",
                Page::Orchestrations => "ui.nav.orchestrations",
                Page::Chats => "ui.nav.chats",
                Page::Accounts => "ui.accounts.title",
                Page::Machine => "ui.settings.tab.machine",
                Page::Shortcuts => "ui.keys.title",
                Page::Appearance => "ui.appearance.title",
                Page::Concierge => "ui.concierge.nav",
            },
        })
    }
}

/// What can be done on a task. `decision`: the request it waits on. Only a review and a plan are
/// answered from here, with the rule of the reviewer's verdict; a permission or a question is
/// read on its card first. `aside`: putting it aside or taking it back, when its group allows it.
pub fn of_task(
    task: &BoardTask,
    decision: Option<&Decision>,
    aside: Option<RowAction>,
    places: &[TaskPlace],
) -> Vec<Command> {
    let mut commands = Vec::new();
    let answers = decision.filter(|d| {
        matches!(
            d.body,
            DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
        )
    });
    if let Some(decision) = answers {
        let choices = decision_choices(&decision.body).into_iter();
        commands.extend(choices.map(Command::Answer));
    }
    let (ends, goes_on): (Vec<_>, Vec<_>) = row_actions(task)
        .into_iter()
        .partition(|action| matches!(action, RowAction::Close | RowAction::Delete));
    commands.extend(goes_on.into_iter().map(Command::Row));
    commands.extend(places.iter().map(|p| Command::Ide(p.path.clone())));
    commands.extend(places.iter().map(|p| Command::Terminal(p.path.clone())));
    commands.push(Command::AddPoint);
    if task.closed_at.is_none() {
        commands.push(Command::Row(match task.pinned_at {
            Some(_) => RowAction::Unpin,
            None => RowAction::Pin,
        }));
    }
    match aside {
        Some(RowAction::Snooze) => commands.extend(SNOOZE_HOURS.map(Command::Snooze)),
        aside => commands.extend(aside.map(Command::Row)),
    }
    commands.extend(ends.into_iter().map(Command::Row));
    commands
}

/// What can be done from everywhere. `waiting`: the tasks of "Your turn" that the filter keeps.
/// `theme`: the one in use, which is not offered.
pub fn anywhere(filtered: bool, waiting: usize, theme: &Appearance) -> Vec<Command> {
    let themes = [Appearance::Light, Appearance::Dark, Appearance::System];
    let mut commands = Vec::new();
    commands.extend(filtered.then_some(Command::ClearFilters));
    commands.extend((waiting > 0).then_some(Command::StartQueue(waiting)));
    commands.push(Command::NewTask);
    let others = themes.into_iter().filter(|other| other != theme);
    commands.extend(others.map(Command::Theme));
    commands.extend(Page::ALL.map(Command::Go));
    commands
}

/// An action with its words: `scope` is what it acts on (the task, the folder), or its family.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub command: Command,
    pub label: String,
    pub scope: String,
}

/// The actions that answer what follows the `>`. Without a word they keep their order, but the
/// first one, which Enter runs, never approves nor changes anything.
pub fn search(mut lines: Vec<Line>, query: &str) -> Vec<Line> {
    if query.trim().is_empty() {
        if let Some(at) = lines.iter().position(|line| line.command.only_opens()) {
            lines[..=at].rotate_right(1);
        }
        return lines;
    }
    let mut ranked: Vec<(u32, Line)> = lines
        .into_iter()
        .filter_map(|line| Some((rank(query, &line.label, &line.scope, |_| None)?, line)))
        .collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, line)| line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::mock::MockClient;
    use honeypot_client::{BoardClient, ServiceClient, VerdictKind, VerdictView};
    use honeypot_core::TaskId;

    fn task(id: &str) -> BoardTask {
        let mut tasks = MockClient::new().board().unwrap().into_iter();
        tasks.find(|t| t.id == TaskId::from(id)).unwrap()
    }

    fn review(kind: Option<VerdictKind>) -> Decision {
        let mut inbox = MockClient::new().inbox().unwrap().into_iter();
        let mut decision = inbox
            .find(|d| matches!(d.body, DecisionBody::DiffReview { .. }))
            .unwrap();
        if let DecisionBody::DiffReview { verdict, .. } = &mut decision.body {
            *verdict = kind.map(|kind| VerdictView {
                agent: "reviewer".into(),
                kind,
                points: vec!["A test is missing".into()],
                criteria: Vec::new(),
            });
        }
        decision
    }

    fn lines(commands: Vec<Command>) -> Vec<Line> {
        commands
            .into_iter()
            .map(|command| Line {
                label: command.label(),
                scope: String::new(),
                command,
            })
            .collect()
    }

    #[test]
    fn a_review_with_a_blocker_is_opened_but_not_approved() {
        let approve = Command::Answer(Choice::ApproveReview);
        let open = Command::Answer(Choice::OpenReview);
        let offered = |kind| of_task(&task("t-theme"), Some(&review(kind)), None, &[]);
        let blocked = offered(Some(VerdictKind::ChangesRequested));
        assert!(blocked.contains(&open) && !blocked.contains(&approve));
        assert!(offered(Some(VerdictKind::Approved)).contains(&approve));
        assert!(offered(None).contains(&approve));
    }

    #[test]
    fn a_permission_is_not_answered_unread() {
        let inbox = MockClient::new().inbox().unwrap();
        let asked = inbox
            .iter()
            .find(|d| matches!(d.body, DecisionBody::Permission { .. }));
        let offered = of_task(&task("t-dates"), asked, None, &[]);
        assert!(asked.is_some());
        assert!(!offered.iter().any(|c| matches!(c, Command::Answer(_))));
    }

    #[test]
    fn enter_right_after_the_sign_changes_nothing() {
        for id in ["t-theme", "t-azure", "t-journal", "t-sort", "t-cache"] {
            let mut commands =
                of_task(&task(id), Some(&review(None)), Some(RowAction::Snooze), &[]);
            commands.extend(anywhere(true, 2, &Appearance::System));
            let count = commands.len();
            let shown = search(lines(commands), " ");
            assert!(shown[0].command.only_opens(), "{id}: {:?}", shown[0]);
            assert_eq!(shown.len(), count);
        }
    }

    #[test]
    fn the_theme_in_use_is_not_offered() {
        let offered = anywhere(false, 0, &Appearance::Dark);
        assert!(!offered.contains(&Command::Theme(Appearance::Dark)));
        assert!(offered.contains(&Command::Theme(Appearance::Light)));
        assert!(!offered.contains(&Command::ClearFilters));
    }

    #[test]
    fn the_requests_are_gone_through_only_when_some_wait() {
        let starts = |waiting| {
            let offered = anywhere(false, waiting, &Appearance::System);
            offered.contains(&Command::StartQueue(waiting))
        };
        assert!(starts(3) && !starts(0));
    }

    #[test]
    fn every_action_has_its_words() {
        use RowAction::*;
        let mut commands = anywhere(true, 2, &Appearance::Imported("x".into()));
        let rows = [Launch, Resume, Pause, Relaunch, Close, Reopen, Delete];
        commands.extend(rows.map(Command::Row));
        commands.extend([Unsnooze, Pin, Unpin].map(Command::Row));
        commands.extend(SNOOZE_HOURS.map(Command::Snooze));
        commands.extend([
            Command::AddPoint,
            Command::Ide(String::new()),
            Command::Terminal(String::new()),
        ]);
        for command in commands {
            let label = command.label();
            assert!(!label.is_empty() && !label.starts_with("ui."), "{label}");
        }
    }
}
