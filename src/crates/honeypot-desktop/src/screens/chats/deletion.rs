//! Deleting a chat: the question, then the call. One where nothing was said goes without a question.

use gpui_kit::*;
use honeypot_core::ChatId;

use super::title;
use crate::app::Shell;
use honeypot_client::ChatSummary;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

pub struct Deletion {
    chat: ChatId,
    title: String,
    busy: bool,
}

/// The bin of a chat, in the list and in the head of the conversation.
pub(super) fn bin(
    id: impl Into<ElementId>,
    chat: &ChatSummary,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let chat = chat.clone();
    icon_button(
        id,
        AppIcon::Trash,
        tr("ui.chats.delete"),
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        cx.stop_propagation();
        ask(shell, &chat, window, cx);
    }))
}

fn ask(shell: &mut Shell, chat: &ChatSummary, window: &mut Window, cx: &mut Context<Shell>) {
    let unused = super::is_unused(shell) && shell.chats.selected.as_ref() == Some(&chat.id);
    shell.chats.deleting = Some(Deletion {
        chat: chat.id.clone(),
        title: title(chat),
        busy: false,
    });
    if unused {
        delete(shell, window, cx);
    }
    cx.notify();
}

fn delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(deletion) = shell.chats.deleting.as_mut().filter(|d| !d.busy) else {
        return;
    };
    deletion.busy = true;
    let (chat, gone) = (deletion.chat.clone(), deletion.chat.clone());
    cx.notify();
    shell.call_or(
        None,
        window,
        cx,
        move |client| client.delete_chat(&chat),
        move |shell, (), _, cx| {
            let st = &mut shell.chats;
            st.deleting = None;
            let at = st.list.iter().position(|c| c.id == gone);
            st.list.retain(|c| c.id != gone);
            if st.selected.as_ref() == Some(&gone) {
                // The one that takes its place in the list, else the last one.
                let next = at.and_then(|at| st.list.get(at)).or(st.list.last());
                st.selected = next.map(|c| c.id.clone());
                st.detail = None;
            }
            cx.notify();
        },
        |shell, _, cx| {
            shell.chats.deleting = None;
            cx.notify();
        },
    );
}

/// `false` when the question was not asked. While the chat is being deleted it stays.
pub fn close_dialog(shell: &mut Shell) -> bool {
    match &shell.chats.deleting {
        None => false,
        Some(deletion) => {
            if !deletion.busy {
                shell.chats.deleting = None;
            }
            true
        }
    }
}

pub fn dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let deletion = shell.chats.deleting.as_ref()?;
    let busy = deletion.busy;
    let shut = cx.listener(|shell: &mut Shell, _: &ClickEvent, _, cx| {
        close_dialog(shell);
        cx.notify();
    });
    let cancel = button(
        "chat-delete-cancel",
        tr("ui.common.cancel"),
        BtnKind::Secondary,
    );
    let label = match busy {
        true => tr("ui.catalog.delete.deleting"),
        false => tr("ui.chats.delete"),
    };
    let confirm = button("chat-delete-confirm", label, BtnKind::Danger);
    let (cancel, confirm) = match busy {
        true => (disabled(cancel), disabled(confirm)),
        false => (
            cancel.on_click(cx.listener(|shell, _, _, cx| {
                close_dialog(shell);
                cx.notify();
            })),
            confirm.on_click(cx.listener(|shell, _, window, cx| delete(shell, window, cx))),
        ),
    };
    let panel = modal_panel(480.)
        .child(dialog_title(
            tr("ui.chats.delete_title"),
            dialog_close("chat-delete-close", !busy).on_click(shut),
        ))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(deletion.title.clone()),
        )
        .child(muted(tr("ui.chats.delete_what")))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(cancel)
                .child(confirm),
        );
    Some(modal("chat-delete", panel))
}
