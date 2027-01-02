//! What the human wrote and the agent has not read yet, on top of the message box: each message can
//! leave now, change, or go away.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{AgentRef, TaskId};

use super::agent_talk::Reader;
use crate::app::Shell;
use crate::dictation;
use crate::screens::conversation::{self, Going, WriteTo};
use honeypot_client::ConversationRef;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{Talk, Work};

/// A waiting message being changed.
pub(super) struct Editing {
    id: String,
    /// Without a picture, an empty text is no message.
    pictures: bool,
    input: Entity<TextareaState>,
}

/// The messages to this agent that its conversation does not show yet.
pub(super) fn going(reader: &Reader) -> Vec<Going> {
    let task = reader.shell.thread.task.clone();
    let to = task.map(|task| WriteTo::Task(task, reader.tab.clone()));
    to.map(|to| conversation::going(reader.shell, &to))
        .unwrap_or_default()
}

/// A message written now waits for the end of the turn: it shows here, not in the conversation.
pub(super) fn queues(reader: &Reader) -> bool {
    let transcript = reader.page().transcript.as_ref();
    let live = transcript.and_then(|transcript| transcript.live);
    live.is_some_and(|live| live.busy && live.queues_mid_turn)
}

fn going_row(message: &Going) -> AnyElement {
    let words = div().flex_1().min_w_0().truncate();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon_colored(
            AppIcon::Waiting,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .child(words.child(message.title()))
        .child(muted(tr("ui.thread.sending")))
        .into_any_element()
}

/// The waiting messages; `None` when there is none. The text being changed stays when its message
/// left meanwhile: the human wrote it, and closes it.
pub(super) fn card(reader: &Reader, talk: Option<&Talk>, cx: &mut Context<Shell>) -> Option<Div> {
    let waiting = talk.map(|talk| talk.waiting.as_slice()).unwrap_or_default();
    let editing = reader.page().editing.as_ref();
    let mut rows = Vec::new();
    let mut edited = false;
    for work in waiting {
        let Work::Human {
            id, text, images, ..
        } = work
        else {
            continue;
        };
        rows.push(match editing.filter(|editing| editing.id == *id) {
            Some(editing) => {
                edited = true;
                edit_row(reader, editing, cx)
            }
            None => row(reader, id, text, images.len(), cx),
        });
    }
    if let Some(editing) = editing.filter(|_| !edited) {
        rows.push(edit_row(reader, editing, cx));
    }
    if queues(reader) {
        rows.extend(going(reader).iter().map(going_row));
    }
    if rows.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .mx_3()
            .pl(px(14.))
            .pr_2()
            .py(px(8.))
            .rounded_t(theme::radius_section())
            .border_t_1()
            .border_l_1()
            .border_r_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE_SOFT))
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(tr("ui.talk.waiting")),
            )
            .children(rows),
    )
}

fn row(
    reader: &Reader,
    id: &str,
    text: &str,
    pictures: usize,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title: SharedString = if text.is_empty() {
        trn("ui.talk.turn.pictures", pictures)
    } else {
        text.lines().next().unwrap_or_default().to_owned().into()
    };
    let agent = ConversationRef::Agent(reader.agent.clone());
    let can_stop = (reader.page().transcript.as_ref())
        .is_some_and(|transcript| transcript.conversation.controls.stop_turn);
    let now = can_stop.then(|| {
        let (agent, id) = (agent.clone(), id.to_owned());
        let button = button(
            SharedString::from(format!("waiting-now-{id}")),
            tr("ui.talk.waiting.now"),
            BtnKind::Ghost,
        );
        with_tooltip(button, tr("ui.talk.waiting.now.hint")).on_click(cx.listener(
            move |shell, _, window, cx| {
                let (agent, id) = (agent.clone(), id.clone());
                shell.call_to(
                    shell.open_machine(),
                    window,
                    cx,
                    move |client| client.send_message_now(&agent, &id),
                    |_, _, _, _| {},
                );
            },
        ))
    });
    let edit = {
        let (tab, id, text) = (reader.tab.clone(), id.to_owned(), text.to_owned());
        icon_button(
            SharedString::from(format!("waiting-edit-{id}")),
            AppIcon::Edit,
            tr("ui.talk.waiting.edit"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            start(shell, &tab, &id, &text, pictures > 0, window, cx)
        }))
    };
    let remove = {
        let id = id.to_owned();
        icon_button(
            SharedString::from(format!("waiting-remove-{id}")),
            AppIcon::Close,
            tr("ui.talk.waiting.remove"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            let (agent, id) = (agent.clone(), id.clone());
            shell.call_to(
                shell.open_machine(),
                window,
                cx,
                move |client| client.remove_message(&agent, &id),
                |_, _, _, _| {},
            );
        }))
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon_colored(
            AppIcon::Waiting,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .child(div().flex_1().min_w_0().truncate().child(title))
        .children(now)
        .child(edit)
        .child(remove)
        .into_any_element()
}

fn edit_row(reader: &Reader, editing: &Editing, cx: &mut Context<Shell>) -> AnyElement {
    let (tab, closed) = (reader.tab.clone(), reader.tab.clone());
    div()
        .flex()
        .items_end()
        .gap_2()
        .child(div().flex_1().min_w_0().child(dictation::beside(
            &editing.input,
            Textarea::new(&editing.input),
            cx,
        )))
        .child(
            icon_button(
                "waiting-save",
                AppIcon::Check,
                tr("ui.talk.waiting.save"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |shell, _, window, cx| {
                if let Some(task) = shell.thread.task.clone() {
                    save(shell, &task, &tab, window, cx);
                }
            })),
        )
        .child(
            icon_button(
                "waiting-cancel",
                AppIcon::Close,
                tr("ui.talk.waiting.cancel"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.thread.page_mut(&closed).editing = None;
                cx.notify();
            })),
        )
        .into_any_element()
}

fn start(
    shell: &mut Shell,
    tab: &Tab,
    id: &str,
    text: &str,
    pictures: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let text = text.to_owned();
    let input = cx.new(|cx| {
        let mut input = TextareaState::new(window, cx)
            .auto_grow(1, 8)
            .submit_on_enter(true);
        input.set_value(text, window, cx);
        input
    });
    let of = tab.clone();
    cx.subscribe_in(
        &input,
        window,
        move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                save(shell, &task, &of, window, cx);
            }
        },
    )
    .detach();
    input.update(cx, |input, cx| input.focus(window, cx));
    shell.thread.page_mut(tab).editing = Some(Editing {
        id: id.to_owned(),
        pictures,
        input,
    });
    cx.notify();
}

/// Sends the new text; it stays on screen when the service refuses it.
fn save(shell: &mut Shell, task: &TaskId, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Tab::Agent(agent) = tab else { return };
    let agent: AgentRef = agent.clone();
    let Some(page) = shell.thread.page_of(task, tab) else {
        return;
    };
    let Some(editing) = &page.editing else { return };
    let text = editing.input.read(cx).value().trim().to_string();
    if text.is_empty() && !editing.pictures {
        return;
    }
    let (id, saved) = (editing.id.clone(), editing.id.clone());
    let (task, tab) = (task.clone(), tab.clone());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.edit_message(&ConversationRef::Agent(agent), &id, &text),
        move |shell, _, _, _| {
            if let Some(page) = shell.thread.page_of(&task, &tab)
                && page.editing.as_ref().is_some_and(|e| e.id == saved)
            {
                page.editing = None;
            }
        },
    );
}
