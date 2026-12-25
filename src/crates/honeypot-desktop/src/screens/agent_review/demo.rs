//! `--screen agent-review-…` (mock): the task of the demo, with its review in the state the name
//! says.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::ask::open_window;
use crate::app::Shell;

/// The task whose review the demo tells.
const TASK: &str = "t-intervenants";

pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_task(&TaskId::from(TASK), window, cx);
    if matches!(name, "agent-review-ask" | "agent-review-fallback") {
        open_window(shell, window, cx);
    }
}
