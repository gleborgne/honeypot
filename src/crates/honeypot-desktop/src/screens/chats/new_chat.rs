//! A new chat (§9) opens at once, on the agent of the project. Its harness, its model and what its
//! agent may do are chosen around the message box, before the first message or later.

use gpui_kit::*;
use honeypot_core::{ChatId, SettingsChange};

use crate::app::Shell;
use crate::harness_check::normalize;
use crate::harness_models;
use honeypot_client::*;
use honeypot_view::own_commands;
use honeypot_view::viewmodel;

/// The harnesses a chat can go to, the one in use included, as the agent files spell them.
pub fn harnesses(shell: &Shell, current: &str) -> Vec<String> {
    let known = viewmodel::chat_harnesses(&shell.store.counters.harnesses);
    let mut names: Vec<String> = known.iter().map(|name| normalize(name)).collect();
    if !names.iter().any(|name| name == current) {
        names.insert(0, current.to_owned());
    }
    names
}

/// Nothing was said in the open chat.
pub fn is_unused(shell: &Shell) -> bool {
    let open = shell.chats.open();
    open.is_some_and(|detail| detail.entries.is_empty() && detail.live.is_none())
}

fn focus_field(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let input = shell.chats.composer.input.clone();
    input.update(cx, |input, cx| input.focus(window, cx));
}

/// "New chat": an empty conversation, ready to be written to. One that is still empty is taken
/// again.
pub(super) fn start(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if is_unused(shell) {
        shell.chats.drawer = None;
        focus_field(shell, window, cx);
        return cx.notify();
    }
    let has_chat_agent = shell.chats.has_chat_agent();
    let harnesses = viewmodel::chat_harnesses(&shell.store.counters.harnesses);
    let request = viewmodel::new_chat(None, None, "", has_chat_agent, &harnesses);
    open(shell, request, None, None, window, cx);
}

/// Another harness: a chat keeps its own, so a new one opens with what was being written and the
/// same rights. A chat where nothing was said makes room for it.
pub fn change_engine(
    shell: &mut Shell,
    harness: String,
    model: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(detail) = shell.chats.open() else {
        return;
    };
    // The default of the harness says its name: an empty model would be the one of the agent.
    let default = || Some(harness_models::list(&harness)?.default.as_ref()?.id.clone());
    let model = Some(model).filter(|m| !m.is_empty()).or_else(default);
    let request = NewChat {
        harness: Some(harness),
        model,
        ..own_commands::same_chat(&detail.summary)
    };
    let mode = detail.conversation.settings.mode;
    let settings = (mode != Default::default()).then(|| SettingsChange {
        mode: Some(mode),
        ..SettingsChange::default()
    });
    let replaced = is_unused(shell).then(|| detail.summary.id.clone());
    open(shell, request, settings, replaced, window, cx);
}

/// `replaced`: the empty chat that goes away once the new one is there.
fn open(
    shell: &mut Shell,
    request: NewChat,
    settings: Option<SettingsChange>,
    replaced: Option<ChatId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(project) = shell.chats.project.clone().filter(|_| !shell.chats.opening) else {
        return;
    };
    shell.chats.opening = true;
    shell.chats.drawer = None;
    cx.notify();
    shell.call_or(
        None,
        window,
        cx,
        move |client| {
            let id = client.create_chat(&project, request)?;
            // The chat is there: what follows does not undo it.
            let set = match settings {
                Some(change) => client
                    .change_settings(&ConversationRef::Chat(id.clone()), &change)
                    .map(|_| ()),
                None => Ok(()),
            };
            let gone = replaced.map_or(Ok(()), |old| client.delete_chat(&old));
            Ok((id, set.and(gone)))
        },
        |shell, (id, after), window, cx| {
            shell.chats.opening = false;
            shell.chats.selected = Some(id);
            if let Err(error) = after {
                shell.store.error = Some(error.into());
            }
            focus_field(shell, window, cx);
            cx.notify();
        },
        |shell, _, cx| {
            shell.chats.opening = false;
            cx.notify();
        },
    );
}
