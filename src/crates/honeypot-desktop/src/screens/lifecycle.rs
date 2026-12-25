//! The lifecycle of an execution in the cockpit (§8): the action bar, the confirmations of the
//! destructive actions, the "why" panel (failure, interruption, paused quota), the task's
//! description and history, and the startup notice of the interrupted executions.
//!
//! The decisions (which action, which reason) come from `viewmodel`; this module only draws them
//! and sends the calls.

use gpui_kit::*;
use honeypot_core::ExecutionId;

use crate::app::Shell;
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::i18n::trf;

mod action_bar;
mod confirmation;
mod reason_panel;
mod task_history;
mod team_bar;

pub use action_bar::{
    BarLook, action_bar, error_line, header_meta, older_banner, resume_all_button, square,
};
pub use confirmation::confirm_overlay;
pub use reason_panel::reason_panel;
pub use task_history::{history_section, task_section};
pub use team_bar::team_bar;

/// A destructive action waiting for its confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    CancelStep,
    CancelExecution,
    /// The same, said for several agents. `run`: theirs, whichever run is on screen.
    StopTeam {
        run: ExecutionId,
    },
    /// Go back to the checkpoint `step`; `label` names it.
    Rewind {
        step: String,
        label: String,
    },
    /// The service refused the go back: the branch is shared. Force it?
    ForceRewind {
        step: String,
        label: String,
    },
}

#[derive(Debug, Default)]
pub struct LifecycleState {
    /// An older execution of the task being read (`None` = the latest).
    pub viewing: Option<ExecutionId>,
    pub confirm: Option<Confirm>,
    /// The action being sent (its button shows "Working…" and ignores clicks).
    pub busy: Option<&'static str>,
    /// The last refused action, shown in the action bar until the next one.
    pub error: Option<String>,
    pub info: Option<TaskInfo>,
    pub quotas: Vec<QuotaState>,
}

impl LifecycleState {
    /// A new task is selected: back to its latest execution, nothing pending.
    pub fn reset(&mut self) {
        self.viewing = None;
        self.confirm = None;
        self.busy = None;
        self.error = None;
        self.info = None;
    }

    /// Reads the task's description and history, and the quotas. Keeps the old values while the
    /// cache loads.
    pub fn reload(&mut self, task: &honeypot_core::TaskId, store: &mut Store) {
        let info = store.at(task).client.task_info(task);
        if let Some(info) = store.keep(info) {
            self.info = Some(info);
        }
        let quotas = store.at(task).client.quotas();
        if let Some(quotas) = store.keep(quotas) {
            self.quotas = quotas;
        }
    }
}

/// Sends a lifecycle call: the button `key` shows "Working…" meanwhile; a refusal stays in the
/// action bar (and, for a blocked go back, opens the force confirmation).
fn run(
    shell: &mut Shell,
    key: &'static str,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<()> + Send + 'static,
    refused: impl FnOnce(&mut Shell, ClientError) + 'static,
) {
    if shell.cockpit.life.busy.is_some() {
        return;
    }
    shell.cockpit.life.busy = Some(key);
    shell.cockpit.life.error = None;
    cx.notify();
    shell.call_to(
        shell.open_machine(),
        window,
        cx,
        move |client| Ok(job(client)),
        move |shell, result, _, cx| {
            shell.cockpit.life.busy = None;
            if let Err(error) = result {
                refused(shell, error);
            }
            cx.notify();
        },
    );
}

fn show_error(shell: &mut Shell, error: ClientError) {
    shell.cockpit.life.error = Some(error.to_string());
}

pub fn open_result(shell: &mut Shell, result: Result<(), String>) {
    if let Err(detail) = result {
        shell.cockpit.life.error =
            Some(trf("ui.lifecycle.open_failed", &[("detail", detail)]).to_string());
    }
}

/// "Go back here" on a checkpoint: asks first.
pub fn ask_rewind(shell: &mut Shell, step: String, label: String, cx: &mut Context<Shell>) {
    shell.cockpit.life.confirm = Some(Confirm::Rewind { step, label });
    cx.notify();
}
