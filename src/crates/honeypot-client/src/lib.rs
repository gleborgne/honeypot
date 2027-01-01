//! The seam between the UI and the HoneyPot service.
//!
//! The UI never holds business logic: it asks a [`ServiceClient`] for data and sends the user's
//! decisions back. Implementations:
//!
//! - [`mock::MockClient`]: realistic in-memory data taken from the design mockups (`--mock`).
//! - [`http::HttpClient`]: the real local service (REST + WebSocket); its calls block.
//! - [`cache::CachedClient`]: wraps the HTTP client so the UI thread never waits on the network:
//!   reads come from a snapshot refreshed in the background, by calls and by service events.
//!
//! The DTOs below are what the screens need; `api.rs` maps the service's JSON onto them.

pub mod accounts;
pub mod agent_review;
pub mod api;
pub mod app_update;
pub mod bell;
pub mod beside;
pub mod board;
pub mod cache;
pub mod cannot_finish;
pub mod code;
pub mod concierge;
pub mod config;
pub mod conversation;
pub mod description;
pub mod facts;
pub mod gate_words;
pub mod groups;
pub mod http;
pub mod launch_preview;
pub mod lifecycle;
pub mod link;
pub mod logbook;
pub mod machine;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod phones;
pub mod places;
pub mod points;
pub mod project_sheet;
pub mod remote;
pub mod results;
pub mod roles;
pub mod settings;
pub mod sign_in;
pub mod task_attachments;
pub mod team;
pub mod tickets;
pub mod tries;
pub mod visit;
pub mod ws;

mod catalog;
mod chats;
mod decisions;
mod error;
mod executions;
mod projects;
mod review;
mod review_code;
pub mod review_guide;
mod service;
mod tasks;

// The demo data take their names from here.
#[cfg(any(test, feature = "mock"))]
use honeypot_core::{ExecutionId, ExecutionStatus, RequestId};

pub use catalog::{
    AgentDetail, AgentSetting, McpLine, OrchStep, OrchestrationSummary, PermissionProfile,
    ProjectSettings, RepoSetting, Scope,
};
pub use chats::{
    AgentSession, AgentTranscript, AttachmentSource, ChatDetail, ChatSummary, FileChange,
    ImageAttachment, LiveSession, NewChat, OutgoingMessage,
};
pub use decisions::{
    Answer, AnswerRequest, CirclesCause, Decision, DecisionBody, PermissionScope, ProposalEdits,
    StallAttempt, StallDetails, StallRule,
};
pub use error::{ClientError, ClientResult};
pub use executions::{
    ArtifactRef, BlockKind, Checkpoint, CheckpointLabel, ControlAction, DiffData, DiffFile,
    DiffKind, DiffLine, DiffStats, ExecutionView, LaneStatus, LaneView, LogEntry, LogFact, LogKind,
    NextDecision, Producer, StepKind, StepView,
};
pub use projects::{Counters, HarnessUsage, ProjectSummary, project_label};
pub use review::{CriterionView, Proof, ReviewView, VerdictKind, VerdictView, Worktree};
pub use review_code::{LastReview, RepoSince, ReviewBase, ReviewClient, ReviewCode, ReviewWords};
pub use review_guide::{ApprovedTask, Decided, GuideClient, ReviewDecision};
pub use service::{BoardReads, ServiceClient, ServiceEvent};
pub use tasks::{
    Badge, ClosedTask, EngineChoice, LaunchOptions, ReleaseOutcome, ReleasedLine, TaskActivity,
    TaskCard, TaskFields, WorkMode,
};
pub use team::{PartModel, TeamAnswer, TeamClient, WhichVersions};

pub use settings::{
    GlobalSettings, HarnessHealth, MachineSettings, NotificationSettings, RootSource,
};

pub use accounts::{AccountRemoval, AccountUse, AccountUseKind, AccountsClient};
pub use agent_review::{
    AgentReviewClient, FilesToReview, FixSent, RemarkAction, RemarksDecided, ReviewAtLaunch,
    ReviewModel, ReviewOffer, ReviewStart, Reviewer,
};
pub use app_update::UpdateClient;
pub use board::BoardClient;
pub use code::CodeClient;
pub use conversation::{ConversationClient, ConversationRef, ConversationState};
pub use groups::{GroupsClient, Links};
/// One entry of a conversation with an agent (`honeypot_core::projection`, as the API sends it).
pub use honeypot_core::MessageDelivery;
pub use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
pub use honeypot_core::{
    AccessMode, ContextUse, SessionControls, SessionSettings, SettingsChange, SlashCommand,
};
pub use launch_preview::{
    LaunchPreview, LaunchPreviewClient, LaunchProblem, LaunchQuestion, LaunchQuota, LaunchRepo,
};
pub use lifecycle::{
    AgentRole, ExecutionSummary, LifecycleClient, QueueReason, QueuedStep, QuotaState, StepAgent,
    TaskInfo,
};
pub use logbook::{Logbook, LogbookClient, PullRequestText, SplitText, WhatHappened};
pub use phones::PhonesClient;
pub use places::{
    BeforeLeaving, ChangedFile, FileChange as PlaceFileChange, FileContent, FolderEntry, FoundFile,
    MergeOutcome, PlaceCommit, PlaceGit, PlaceKind, PlacesClient, Proposal, TaskPlace,
};
pub use points::{
    DraftSaved, Judgement, NewPoint, PointEdit, PointsClient, PointsRoute, Recipient, When,
};
pub use project_sheet::{LaunchError, ProjectSheetClient, SheetChange, SheetChanged};
pub use remote::{ChatActivity, RemoteClient};
pub use results::{
    AnswerState, AskedQuestion, DocumentEdit, DocumentVersion, GivenAnswer, Made, NewRemark,
    PublishedFile, QuestionReply, Reacted, Reaction, ReactionKind, ResultsClient, SendRemarks,
    SentRemarks, TaskQuestion, TaskResult,
};
pub use roles::{RoleView, RolesClient, RolesView};
pub use sign_in::{ExternalAuth, SignInClient, SignInFlow, SignInState, SignInStatus};
pub use task_attachments::{TaskAttachment, TaskAttachmentClient, UploadedAttachment};
pub use tickets::TicketsClient;
pub use tries::TriesClient;
pub use visit::VisitClient;
