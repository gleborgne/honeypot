//! Reading and saving the settings of the machine, and changing the root folder.

use std::path::PathBuf;

use gpui_kit::*;

use crate::app::Shell;
use crate::setup::{self, SetupError};
use honeypot_client::*;
use honeypot_ui::i18n::tr;

/// Runs a client call off the UI thread; `done` gets the result back on it. Unlike
/// `Shell::call`, errors stay on this page instead of the banner.
pub(crate) fn run<T: Send + 'static>(
    shell: &Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, ClientResult<T>, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = shell.store.client.clone();
    let running = cx
        .background_executor()
        .spawn(async move { job(client.as_ref()) });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            done(shell, result, window, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Reads the settings (and the harness health the first time).
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.global.loading {
        return;
    }
    shell.global.loading = true;
    super::tickets_card::load(shell, window, cx);
    run(
        shell,
        window,
        cx,
        |client| client.global_settings(),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.loading = false;
            match result {
                Ok(view) => st.view = Some(view),
                Err(e) => st.status = Some(Err(e.to_string())),
            }
        },
    );
}

pub(super) fn check_harnesses(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.global.checking {
        return;
    }
    shell.global.checking = true;
    run(
        shell,
        window,
        cx,
        |client| client.harness_health(),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.checking = false;
            match result {
                Ok(health) => st.health = Some(health),
                Err(e) => st.status = Some(Err(e.to_string())),
            }
        },
    );
}

/// Saves the settings changed by `change`.
pub(crate) fn save(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    change: impl FnOnce(&mut MachineSettings),
) {
    let Some(view) = &shell.global.view else {
        return;
    };
    let mut settings = view.settings.clone();
    change(&mut settings);
    shell.global.saving = true;
    shell.global.status = None;
    run(
        shell,
        window,
        cx,
        move |client| client.save_global_settings(settings),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.saving = false;
            st.status = Some(match result {
                Ok(view) => {
                    st.view = Some(view);
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            });
        },
    );
}

/// The language: saved, then applied to the whole UI. `None` follows the system.
pub(super) fn set_language(
    shell: &mut Shell,
    code: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    save(shell, window, cx, |s| s.language = code.map(str::to_owned));
    let applied = code
        .map(str::to_owned)
        .unwrap_or_else(honeypot_i18n::detect_locale);
    shell.set_language(&applied, window, cx);
}

/// "Change…": pick a folder, check it (an empty folder gets a new root folder), save it.
pub(super) fn change_root(window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.onboarding.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            match root_for(&path, shell.service.is_live()) {
                Ok(root) => {
                    shell.global.root_error = None;
                    save(shell, window, cx, |s| s.root = Some(root));
                }
                Err(e) => shell.global.root_error = Some(e.message()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// The folder chosen as the new root: a root folder as is, an empty folder once scaffolded.
pub(super) fn root_for(path: &std::path::Path, live: bool) -> Result<PathBuf, SetupError> {
    let text = path.display().to_string();
    match setup::check_existing(&text) {
        Ok(root) => Ok(root),
        Err(SetupError::NotARoot(_)) if live && setup::new_root_in(path) == path => {
            setup::create(&text)
        }
        Err(SetupError::NotARoot(_)) if !live => Ok(path.to_path_buf()),
        Err(e) => Err(e),
    }
}
