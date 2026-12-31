//! The launch of a task just created. Preparing the folders of its agents takes seconds: the
//! dialog is closed by then, the human works on, and the card on top says where it stands.

use super::created::News;
use super::*;
use crate::app::Route;
use crate::screens::launch::LaunchDialog;
use crate::screens::launch_checks::{KeptCode, Start};

/// The task to start.
pub(super) struct NewLaunch {
    pub task: TaskId,
    pub title: String,
    pub links: Links,
}

/// A launch that was refused, ready to be asked again with the same choices.
pub(super) struct Retry {
    dialog: LaunchDialog,
    code: KeptCode,
}

/// The run of this task is on its way: a second launch would start a second one.
pub fn is_launching(shell: &Shell, task: &TaskId) -> bool {
    shell.new_task.launching.contains(task)
}

pub(super) fn leave(
    shell: &mut Shell,
    new: NewLaunch,
    options: LaunchOptions,
    start: Start,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let NewLaunch { task, title, links } = new;
    // The next form starts with no choice of this one.
    let code = shell.checks.leave_with(&task);
    shell.new_task.launching.push(task.clone());
    created::say(
        shell,
        task.clone(),
        title.clone(),
        News::Launching,
        window,
        cx,
    );
    let (sent, asked) = (task.clone(), options.clone());
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| start.leave(client, || client.start_execution(&sent, asked)),
        move |shell, result, window, cx| {
            shell.new_task.launching.retain(|other| *other != task);
            shell.store.refresh();
            let news = match result {
                Ok(_) => {
                    // The page of a task to prepare becomes the one of its run.
                    let shown = shell.cockpit.selected.as_ref() == Some(&task);
                    if shown && shell.route == Route::Thread {
                        shell.open_task(&task, window, cx);
                    }
                    News::Launched
                }
                // The task exists: the next try starts that one. The human may be writing
                // elsewhere by now: the card opens the dialog, it does not come by itself.
                Err(error) => {
                    let recipe = Some(options.orchestration.clone());
                    let (id, name) = (task.clone(), title.clone());
                    let dialog = LaunchDialog::new(id, name, links, recipe, &shell.store)
                        .refused(options, &error);
                    News::NotLaunched(Box::new(Retry { dialog, code }))
                }
            };
            created::say(shell, task, title, news, window, cx);
        },
    );
}

pub(super) fn again(shell: &mut Shell, retry: Retry, cx: &mut Context<Shell>) {
    shell.checks.go_on_with(retry.code);
    shell.launch = Some(retry.dialog);
    cx.notify();
}
