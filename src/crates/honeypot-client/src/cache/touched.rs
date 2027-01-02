//! Which values an event of the service touches. No `_` in [`touches`]: a new value does not
//! compile until somebody says what changes it. One that is forgotten stays on screen, old.

use honeypot_api::changes::{Change, Topic};

use super::agent_review::ReviewKey;
use super::points::PointsKey;
use super::project_sheet::SheetKey;
use super::results::ResultsKey;
use super::team::TeamKey;
use super::*;

/// How many events are remembered, for the reads they caught on their way.
const KEPT: usize = 256;

/// The last events, each with the number of the reads started before it ([`State::asks`]).
#[derive(Default)]
pub(super) struct Changes {
    last: VecDeque<(u64, Change)>,
    /// The number of the last one forgotten.
    forgotten: u64,
}

impl State {
    /// An event arrived: what it touches is stale, also what is being read right now.
    pub(super) fn touch(&mut self, change: Change) {
        if touches(&change, &Key::Kanban) {
            self.lists += 1;
        }
        for (key, entry) in &mut self.entries {
            entry.stale |= touches(&change, key);
        }
        let at = self.asks();
        self.changes.last.push_back((at, change));
        if self.changes.last.len() > KEPT
            && let Some((at, _)) = self.changes.last.pop_front()
        {
            self.changes.forgotten = at;
        }
    }

    /// Whether an event touched this value after the read `asked` started.
    pub(super) fn touched_since(&self, key: &Key, asked: u64) -> bool {
        let since = self.changes.last.iter().rev();
        asked < self.changes.forgotten
            || since
                .take_while(|(at, _)| *at > asked)
                .any(|(_, change)| touches(change, key))
    }
}

/// What a value is about, and the topics that change it.
struct About<'a> {
    task: Option<&'a TaskId>,
    run: Option<&'a ExecutionId>,
    topics: &'static [Topic],
}

pub(super) fn touches(change: &Change, key: &Key) -> bool {
    if change.is_everything() {
        return true;
    }
    let about = about(key);
    let same_task = match (&change.task, about.task) {
        (Some(changed), Some(task)) => changed == task,
        _ => true,
    };
    // What a task says without naming a run is not in the conversations of its agents.
    let same_run = match (&change.execution, about.run) {
        (Some(changed), Some(run)) => changed == run,
        (None, Some(_)) => change.task.is_none() || change.has(Topic::Files),
        _ => true,
    };
    same_task && same_run && about.topics.iter().any(|topic| change.has(*topic))
}

fn about(key: &Key) -> About<'_> {
    use Topic as T;
    // The lists, and what depends on other tasks too: an event of any task counts.
    let all = |topics| About {
        task: None,
        run: None,
        topics,
    };
    let of = |task, topics| About {
        task: Some(task),
        run: None,
        topics,
    };
    let in_run = |run, topics| About {
        task: None,
        run: Some(run),
        topics,
    };
    match key {
        Key::Board => all(&[T::Talk, T::Work, T::Glance, T::Private, T::Alerts, T::Read]),
        Key::Kanban => all(&[T::Talk, T::Work, T::Glance, T::Alerts]),
        Key::Projects => all(&[T::Work, T::Chats]),
        Key::ClosedTasks => all(&[T::Work, T::Glance]),
        Key::Counters => all(&[T::Work, T::Alerts, T::Accounts, T::Chats]),
        Key::Inbox => all(&[T::Work, T::Alerts, T::Chats, T::Accounts, T::Concierge]),
        Key::Tries => all(&[T::Work]),
        Key::Quotas => all(&[T::Work, T::Accounts]),
        Key::Accounts => all(&[T::Accounts]),
        Key::SignIn(_) => all(&[T::Accounts]),
        Key::Concierge => all(&[T::Concierge]),
        Key::Visit => all(&[T::Visit, T::Read]),
        Key::Chats(_) => all(&[T::Chats]),
        Key::Chat(_) => all(&[T::Chats, T::Typed]),
        // Changed by the root folder only, which touches everything.
        Key::Groups
        | Key::Orchestrations
        | Key::OrchestrationsIn(_)
        | Key::Settings(_)
        | Key::Origins => all(&[]),
        Key::Agents(_) => all(&[T::Accounts]),
        // They say what other tasks do: one this task waits for, one that holds a repository.
        Key::TaskInfo(_) => all(&[T::Work]),
        Key::LaunchPreview(_) => all(&[T::Work, T::Files, T::Accounts]),
        Key::Code(_) | Key::CodeHere(_) => all(&[T::Work, T::Files]),
        Key::Execution(task) | Key::ExecutionRecord(task) | Key::ExecutionById(task, _) => {
            of(task, &[T::Talk, T::Work])
        }
        Key::BoardTask(task) => of(
            task,
            &[T::Talk, T::Work, T::Glance, T::Private, T::Alerts, T::Read],
        ),
        Key::Thread(task) => of(
            task,
            &[T::Talk, T::Work, T::Glance, T::Private, T::Alerts, T::Chats],
        ),
        Key::TaskAgents(task) => of(task, &[T::Talk, T::Work, T::Accounts]),
        Key::TaskAttachments(_, task) => of(task, &[T::Work]),
        Key::Logbook(task) => of(task, &[T::Talk, T::Work, T::Glance, T::Private, T::Files]),
        Key::Notes(task) => of(task, &[T::Talk, T::Work, T::Private]),
        Key::Documents(task) | Key::Document(task, _) => of(task, &[T::Work, T::Private, T::Read]),
        Key::Review(task) => of(task, &[T::Work, T::Files, T::Private]),
        Key::Places(task)
        | Key::Folder(task, ..)
        | Key::FoundFiles(task, _)
        | Key::File(task, ..)
        | Key::FileDiff(task, ..) => of(task, &[T::Files]),
        Key::Results(key) => match key {
            ResultsKey::Result(task, ..) => {
                of(task, &[T::Work, T::Glance, T::Private, T::Files, T::Read])
            }
            ResultsKey::DocumentAt(task, ..)
            | ResultsKey::Versions(task, _)
            | ResultsKey::Questions(task) => of(task, &[T::Work, T::Private, T::Read]),
            ResultsKey::PrivateNotes(task) | ResultsKey::Remarks(task) => {
                of(task, &[T::Work, T::Private])
            }
            ResultsKey::Orphans(task, _) => of(task, &[T::Work, T::Files, T::Glance]),
        },
        Key::Points(PointsKey::Route(task) | PointsKey::Private(task) | PointsKey::Draft(task)) => {
            of(task, &[T::Work, T::Private])
        }
        Key::AgentReview(ReviewKey::Offer(task) | ReviewKey::Cost(task, _)) => {
            of(task, &[T::Work, T::Files, T::Private, T::Accounts])
        }
        Key::AgentReview(ReviewKey::AtLaunch(_)) => all(&[T::Accounts]),
        Key::Team(TeamKey::Proposal(task)) => of(task, &[T::Work, T::Accounts]),
        Key::Team(TeamKey::View(task, _)) => of(task, &[T::Talk, T::Work]),
        Key::Sheet(key) => match key {
            SheetKey::Overview(_) => all(&[T::Work, T::Files, T::Sheet]),
            SheetKey::Pulls(_) => all(&[T::Work, T::Sheet]),
            SheetKey::Memory(_) | SheetKey::Repeats(_) => all(&[T::Work, T::Sheet]),
            SheetKey::Conversation(_) => all(&[T::Work, T::Sheet, T::Chats]),
        },
        Key::Log(run) | Key::Sessions(run) => in_run(run, &[T::Talk, T::Work, T::Accounts]),
        Key::Transcript(run, _) | Key::Recent(run, ..) => {
            in_run(run, &[T::Talk, T::Typed, T::Work])
        }
        Key::Diff(run) => in_run(run, &[T::Files]),
    }
}
