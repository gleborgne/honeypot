//! `--screen update-…` (mock): the update in each of its states. Nothing is looked for, downloaded
//! or installed.

use honeypot_client::app_update::{
    HeldAgent, HeldAgentState, HeldRun, HoldState, LastUpdate, StoppedTask,
};
use honeypot_core::{ExecutionId, TaskId};
use honeypot_view::app_update::{AppUpdate, Ending, Offer, Stage, Way};
use jiff::{SignedDuration, Timestamp};

use super::Updater;

pub const SCREENS: &[&str] = &[
    "update-ready",
    "update-popover",
    "update-waiting",
    "update-cut",
    "update-done",
    "update-failed",
    "update-settings",
    "update-settings-download",
    "update-settings-never",
    "update-linux",
];

/// The state a `--screen` shows; for the others, a copy that is up to date.
pub fn updater(screen: Option<&str>) -> Updater {
    let now = Timestamp::now();
    let mut state = AppUpdate {
        checked_at: Some(now - SignedDuration::from_hours(2)),
        ..AppUpdate::new("0.2.0", Way::ByItself)
    };
    let Some(name) = screen.filter(|name| SCREENS.contains(name)) else {
        return Updater::fixed(state);
    };
    state.offer = Some(Offer {
        version: "0.3.0".into(),
        news: vec![
            "HoneyPot se met à jour sans perdre le travail des agents".into(),
            "Une tâche peut partir d'un ticket GitHub".into(),
        ],
        page: super::page_of("0.3.0"),
    });
    state.stage = Stage::Ready { command: None };
    state.hold = Some(hold(now));
    let last = LastUpdate {
        resumed: 2,
        waiting: vec![StoppedTask {
            task: TaskId::from("t-csv"),
            title: "Export CSV des inscrits".into(),
        }],
        stopped: vec![],
    };
    match name {
        "update-waiting" | "update-cut" => state.stage = Stage::Waiting,
        "update-done" => {
            state.current = "0.3.0".into();
            state.offer = None;
            state.stage = Stage::Nothing;
            state.ending = Some((Ending::Updated, last));
        }
        "update-failed" => {
            let detail = "the installer stopped: exit code: 5\n\nSetup version: Inno Setup\n\
                          The app is still running."
                .into();
            state.ending = Some((Ending::Failed { detail }, last));
        }
        "update-settings-download" => {
            state.stage = Stage::Downloading {
                done: 45,
                total: 100,
            }
        }
        "update-settings-never" => state = AppUpdate::new("0.2.0", Way::Never),
        "update-linux" => {
            state.way = Way::ByCommand;
            state.stage = Stage::Ready {
                command: Some("sudo apt install '/home/moi/honeypot_0.3.0_amd64.deb'".into()),
            };
        }
        _ => {}
    }
    Updater::fixed(state)
}

fn hold(now: Timestamp) -> HoldState {
    let run = |task: &str, title: &str, agent: &str, state, minutes| HeldRun {
        execution: ExecutionId::from(task),
        task: Some(TaskId::from(task)),
        title: title.into(),
        at_rest: state != HeldAgentState::Working,
        waits_for_human: state == HeldAgentState::WaitsForHuman,
        starts_step_again: false,
        agents: vec![HeldAgent {
            name: agent.into(),
            state,
            since: Some(now - SignedDuration::from_mins(minutes)),
        }],
    };
    HoldState {
        held: true,
        runs: vec![
            run(
                "t-azure",
                "Import des tickets Azure DevOps",
                "dev-claude",
                HeldAgentState::Working,
                4,
            ),
            run(
                "t-quota",
                "Quota Claude dans la barre",
                "dev-codex",
                HeldAgentState::AtRest,
                1,
            ),
            run(
                "t-csv",
                "Export CSV des inscrits",
                "analyste",
                HeldAgentState::WaitsForHuman,
                20,
            ),
        ],
        ..HoldState::default()
    }
}

/// A click on "Update" in a demo.
pub(super) fn begin(updater: &Updater) {
    updater.change(|st| {
        st.stage = Stage::Waiting;
        st.ending = None;
        st.hold = Some(hold(Timestamp::now()));
    });
}
