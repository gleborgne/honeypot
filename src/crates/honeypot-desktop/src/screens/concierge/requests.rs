//! Reading and writing the concierge through the service.

use gpui_kit::*;

use super::agent_card::harness_names;
use crate::app::Shell;
use crate::harness_check;
use crate::screens::global_settings::run;
use honeypot_client::ClientResult;
use honeypot_client::concierge::*;
use honeypot_ui::i18n::tr;

/// Reads the concierge and its settings. Called when the page opens (and by "Reload").
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.concierge_page.loading {
        return;
    }
    let st = &mut shell.concierge_page;
    st.loading = true;
    st.synced = false;
    st.conflict = false;
    run(
        shell,
        window,
        cx,
        |client| {
            let view = client.concierge()?;
            let settings = client.concierge_settings().ok();
            Ok((view, settings))
        },
        |shell, result, window, cx| {
            shell.concierge_page.loading = false;
            match result {
                Ok((view, settings)) => {
                    shell.concierge_page.settings = settings;
                    shell.store.concierge = view.clone();
                    if shell.concierge_page.draft_harness.is_none() {
                        let first = harness_names(shell)
                            .into_iter()
                            .find(|h| !harness_check::is_missing(h));
                        shell.concierge_page.draft_harness = first;
                    }
                    if let Some(view) = view {
                        shell.concierge_page.sync(&view, window, cx);
                    }
                }
                Err(e) => shell.concierge_page.status = Some(Err(e.to_string())),
            }
        },
    );
}

/// The service said the concierge changed: read it again, quietly (what is typed stays).
pub fn reload_quietly(shell: &mut Shell) {
    if let Some(view) = shell
        .store
        .keep(shell.store.client.concierge())
        .filter(|v| v.is_some())
    {
        shell.store.concierge = view;
    }
}

/// "Faire le point": the digest arrives with a service event; until then the panel spins.
pub fn request_digest(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    // Show the spinner at once: the service says "running" with its next event.
    if let Some(view) = shell.store.concierge.as_mut() {
        view.status = ConciergeStatus::Running;
    }
    cx.notify();
    run(
        shell,
        window,
        cx,
        |client| {
            client.request_digest()?;
            client.concierge()
        },
        |shell, result, _, _| match result {
            Ok(view) => shell.store.concierge = view,
            Err(e) => {
                shell.store.error =
                    Some(format!("{} {e}", tr("ui.concierge.refresh_failed")).into());
                reload_quietly(shell);
            }
        },
    );
}

/// Applies the outcome of a write of the agent file or of the settings.
fn finish(
    shell: &mut Shell,
    result: ClientResult<(ConciergeWrite, Option<ConciergeView>)>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.concierge_page.saving = false;
    shell.concierge_page.creating = false;
    let status = match result {
        Ok((ConciergeWrite::Saved, view)) => {
            shell.concierge_page.conflict = false;
            shell.store.concierge = view.clone();
            if let Some(view) = view {
                shell.concierge_page.sync(&view, window, cx);
            }
            Ok(())
        }
        Ok((ConciergeWrite::Conflict, _)) => {
            shell.concierge_page.conflict = true;
            Err(tr("ui.concierge.settings.conflict").to_string())
        }
        Ok((ConciergeWrite::Invalid(diagnostics), _)) => Err(diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join(" ")),
        Err(e) => Err(e.to_string()),
    };
    shell.concierge_page.status = Some(status);
}

pub(super) fn save_agent(
    shell: &mut Shell,
    patch: AgentPatch,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.concierge_page.saving = true;
    shell.concierge_page.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let write = client.update_concierge_agent(patch)?;
            Ok((write, client.concierge()?))
        },
        finish,
    );
}

pub(super) fn save_settings(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    change: impl FnOnce(&mut ConciergeSettings),
) {
    let Some(mut settings) = shell.concierge_page.settings.clone() else {
        return;
    };
    change(&mut settings);
    shell.concierge_page.saving = true;
    shell.concierge_page.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let saved = client.save_concierge_settings(settings)?;
            Ok((saved, client.concierge()?))
        },
        |shell, result, window, cx| {
            let st = &mut shell.concierge_page;
            st.saving = false;
            st.status = Some(match result {
                Ok((saved, view)) => {
                    st.settings = Some(saved);
                    shell.store.concierge = view;
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            });
            let _ = (window, cx);
        },
    );
}

pub(super) fn create_agent(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.concierge_page;
    let Some(harness) = st.draft_harness.clone() else {
        return;
    };
    let draft = AgentDraft {
        harness,
        model: Some(st.draft_model.read(cx).value().to_string()),
        effort: st.draft_effort.clone(),
    };
    st.creating = true;
    st.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let write = client.create_concierge_agent(draft)?;
            let view = client.concierge()?;
            let settings = client.concierge_settings().ok();
            Ok((write, view, settings))
        },
        |shell, result, window, cx| {
            let result = result.map(|(write, view, settings)| {
                if write == ConciergeWrite::Saved {
                    shell.concierge_page.settings = settings;
                }
                (write, view)
            });
            finish(shell, result, window, cx);
        },
    );
}

pub(super) fn open_agent_file(shell: &mut Shell) {
    let Some(path) = shell
        .store
        .concierge
        .as_ref()
        .and_then(|v| v.agent_path.clone())
    else {
        return;
    };
    if let Err(e) = crate::opener::open_in_ide(&path.display().to_string()) {
        shell.concierge_page.status = Some(Err(e));
    }
}
