//! What each live event touches, for the clients that keep what they read (`honeypot_api::changes`).
//!
//! No `_` in these matches: a new event does not compile until somebody says what it touches. One
//! that is forgotten leaves a screen on an old value.

use honeypot_api::changes::{Change, Topic};
use honeypot_core::ExecutionEvent;
use honeypot_engine::EngineEvent;

use super::{Core, Frame};

/// `None`: nothing anybody keeps.
pub(crate) fn of_engine(core: &Core, event: &EngineEvent) -> Option<Change> {
    let topics: &[Topic] = match event {
        EngineEvent::Journal { envelope, .. } => of_run(&envelope.event),
        // A paragraph, which the journal says again once the message is complete.
        EngineEvent::Delta { .. } => &[Topic::Typed],
        EngineEvent::Notification { .. } | EngineEvent::TaskProposed { .. } => &[Topic::Work],
        // The service writes the rule in the root folder.
        EngineEvent::PermissionLearned { .. } => &[Topic::Everything],
    };
    let run = event.execution();
    Some(Change {
        task: core.exec_ref(run).map(|exec| exec.task),
        execution: Some(run.clone()),
        project: None,
        topics: topics.to_vec(),
    })
}

fn of_run(event: &ExecutionEvent) -> &'static [Topic] {
    use ExecutionEvent as E;
    match event {
        E::AgentMessage { .. }
        | E::ToolCall { .. }
        | E::AgentImages { .. }
        | E::AgentProgress { .. }
        | E::AgentRenamed { .. }
        | E::AgentContext { .. }
        | E::AgentReminded { .. }
        | E::AgentMailSent(_)
        | E::AgentMailSettled { .. }
        | E::HarnessSessionId { .. }
        | E::BackgroundCommandChanged(_)
        | E::ConversationCompacted { .. } => &[Topic::Talk],
        // A command or an edit may have written files.
        E::ToolResult { .. } => &[Topic::Talk, Topic::Files],
        E::AgentTurnCompleted { .. }
        | E::AgentTurnStopped { .. }
        | E::Checkpoint { .. }
        | E::CheckpointRestored { .. }
        | E::WorkspacePrepared { .. }
        | E::WorktreeCreated { .. }
        | E::WorktreeRemoved { .. }
        | E::WorktreeIntegrated { .. }
        | E::HandEdits(_)
        | E::StatusChanged { .. }
        | E::AgentStatusChanged { .. }
        | E::Rewound { .. } => &[Topic::Talk, Topic::Work, Topic::Files],
        E::Started { .. }
        | E::StepStateChanged { .. }
        | E::ArtifactWritten { .. }
        | E::PermissionRequested { .. }
        | E::PermissionAnswered { .. }
        | E::HumanRequested { .. }
        | E::HumanAnswered { .. }
        | E::AgentSessionStarted { .. }
        | E::AccountSwitched(_)
        | E::AgentOutOfCredit(_)
        | E::AgentRegistered { .. }
        | E::AgentPlanReset { .. }
        | E::AgentPlanFinished { .. }
        | E::HumanMessage { .. }
        | E::HumanMessageDelivered { .. }
        | E::HumanMessageEdited { .. }
        | E::HumanMessageRemoved { .. }
        | E::ReplySuggested(_)
        | E::AgentSettingsChanged { .. }
        | E::AgentSignedOut { .. }
        | E::AgentError { .. }
        | E::AgentMailOverdue { .. }
        | E::TaskUpdate(_)
        | E::GateOpened(_)
        | E::GateAnswered(_)
        | E::PointMarked(_)
        | E::Team(_)
        | E::RequestsWithdrawn { .. } => &[Topic::Talk, Topic::Work],
    }
}

/// `None`: nothing anybody keeps.
pub(crate) fn of_frame(frame: &Frame) -> Option<Change> {
    Some(match frame {
        Frame::Hello { .. } => return None,
        Frame::TaskEvent { task, .. }
        | Frame::TaskDeleted { task, .. }
        | Frame::QuestionsReleased { task } => Change::in_task(task.clone(), &[Topic::Work]),
        Frame::PlacesChanged { task } => {
            Change::in_task(task.clone(), &[Topic::Work, Topic::Files])
        }
        Frame::TaskGlanceChanged { task } => Change::in_task(task.clone(), &[Topic::Glance]),
        Frame::PrivateNotesChanged { task } | Frame::PrivateDraftsChanged { task } => {
            Change::in_task(task.clone(), &[Topic::Private])
        }
        Frame::ChatEvent { project, .. } => Change {
            project: Some(project.clone()),
            ..Change::of(&[Topic::Chats])
        },
        Frame::ChatTyped { project, .. } => Change {
            project: Some(project.clone()),
            ..Change::of(&[Topic::Typed])
        },
        Frame::ProjectSheetChanged { project } => Change {
            project: Some(project.clone()),
            ..Change::of(&[Topic::Sheet])
        },
        Frame::StallAlertsChanged { .. } => Change::of(&[Topic::Alerts]),
        Frame::ConciergeChanged => Change::of(&[Topic::Concierge]),
        Frame::VisitChanged { read: false, .. } => Change::of(&[Topic::Visit]),
        Frame::VisitChanged { read: true, .. } => Change::of(&[Topic::Visit, Topic::Read]),
        Frame::SignInChanged | Frame::AccountsChanged => Change::of(&[Topic::Accounts]),
        Frame::ProjectEvent { .. }
        | Frame::GlobalEvent { .. }
        | Frame::CatalogReloaded { .. }
        | Frame::ConfigChanged { .. }
        | Frame::Lagged { .. } => Change::of(&[Topic::Everything]),
    })
}
