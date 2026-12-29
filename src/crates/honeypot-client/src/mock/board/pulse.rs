//! What the agents of the big demo task do right now.

use honeypot_core::projection::{
    Activity, AgentPulse, AgentWait, CheckResult, FileOutcome, OpenAction, SharedFile, TouchedFile,
    Tracking, WaitReason,
};

use crate::mock::mock_ago;

fn action(call: &str, tool: &str, activity: Activity, target: &str, minutes: i64) -> OpenAction {
    OpenAction {
        call: call.into(),
        tool: tool.into(),
        activity,
        purpose: None,
        target: Some(target.into()),
        agents: Vec::new(),
        started_at: mock_ago(minutes * 60),
        seq: 1,
    }
}

/// `minutes`: since its last sign.
pub(super) fn pulse_of(agent: &str, minutes: i64) -> AgentPulse {
    let seen = AgentPulse {
        seen_at: Some(mock_ago(minutes * 60)),
        reported_at: Some(mock_ago(minutes * 60)),
        ..AgentPulse::default()
    };
    let file = |path: &str, outcome| TouchedFile {
        path: path.into(),
        outcome,
        at: mock_ago(minutes * 60),
    };
    match agent {
        "lot-5" => AgentPulse {
            reported_at: Some(mock_ago(25 * 60)),
            tracking: Tracking {
                actions: 42,
                signs: 2,
                reminders: 1,
                quiet_actions: 18,
                quiet_since: Some(mock_ago(25 * 60)),
                ..Tracking::default()
            },
            actions: vec![
                action("a", "Bash", Activity::Unknown, "npm run build", 4),
                action("b", "Edit", Activity::Editing, "src/app/menu.tsx", 2),
            ],
            files: vec![
                file("src/app/main.tsx", FileOutcome::Confirmed),
                file("src/app/map.tsx", FileOutcome::Confirmed),
                file("src/app/theme.ts", FileOutcome::Failed),
                file("src/app/menu.tsx", FileOutcome::Attempted),
            ],
            check: Some(CheckResult {
                name: "test".into(),
                passed: false,
                at: mock_ago(9 * 60),
            }),
            ..seen
        },
        "lot-5-relecture" => AgentPulse {
            last_action: Some(action(
                "c",
                "Read",
                Activity::Exploring,
                "src/app/main.tsx",
                minutes,
            )),
            tracking: Tracking {
                actions: 9,
                signs: 3,
                quiet_actions: 1,
                quiet_since: Some(mock_ago(minutes * 60)),
                ..Tracking::default()
            },
            ..seen
        },
        _ => seen,
    }
}

pub(super) fn wait_of(agent: &str) -> Option<AgentWait> {
    let (reason, agents) = match agent {
        "chantier" => (WaitReason::Children, vec!["lot-5".into(), "lot-6".into()]),
        "lot-6" => (WaitReason::Human, Vec::new()),
        _ => return None,
    };
    Some(AgentWait {
        reason,
        since: Some(mock_ago(6 * 60)),
        agents,
    })
}

/// Another agent expects something from the one that runs the work.
pub(super) fn requests_to(agent: &str) -> honeypot_core::projection::RequestCount {
    honeypot_core::projection::RequestCount {
        waiting: usize::from(agent == "chantier"),
        lost: 0,
        overdue: usize::from(agent == "chantier"),
    }
}

/// The author and the reviewer of a lot, in the same worktree, change the same file.
pub(super) fn shared_files_of(agent: &str) -> Vec<SharedFile> {
    let other = match agent {
        "lot-5" => "lot-5-relecture",
        "lot-5-relecture" => "lot-5",
        _ => return Vec::new(),
    };
    vec![SharedFile {
        path: "src/app/main.tsx".into(),
        agents: vec![other.into()],
    }]
}
