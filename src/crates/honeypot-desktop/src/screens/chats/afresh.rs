//! `/clear`: a new chat takes the place of the open one, with the same agent and settings.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_view::own_commands;

/// Opens the new chat; `text` waits in the message box. A chat where nothing was said is kept.
pub fn start_afresh(shell: &mut Shell, text: String, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.chats;
    let next = match (&st.project, st.open()) {
        (Some(project), Some(detail)) => Some((
            project.clone(),
            own_commands::same_chat(&detail.summary),
            own_commands::kept_settings(&detail.conversation.settings),
            detail.entries.is_empty(),
        )),
        _ => None,
    };
    let Some((project, request, settings, empty)) = next else {
        return;
    };
    let composer = &mut shell.chats.composer;
    composer.commands.close();
    composer
        .input
        .update(cx, |input, cx| input.set_value(text, window, cx));
    cx.notify();
    if empty {
        return;
    }
    shell.call(
        window,
        cx,
        move |client| client.create_chat(&project, request),
        move |shell, id, window, cx| {
            shell.chats.selected = Some(id.clone());
            let Some(settings) = settings else {
                return;
            };
            let chat = ConversationRef::Chat(id);
            shell.call(
                window,
                cx,
                move |client| client.change_settings(&chat, &settings),
                |_, _, _, _| {},
            );
        },
    );
}
