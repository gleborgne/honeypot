//! "To try": what only the human can check, over all the tasks, in one dialog opened from the
//! Board. Ticked, a line stays until the dialog closes, so that it can be undone; "something is
//! wrong" opens one field under the line, and adds a point to its task.
//!
//! What is shown and in which order is worked out in `honeypot_view::tries`.

use std::collections::HashSet;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{TryPlace, TryVerdict};

use crate::app::Shell;
use crate::dictation;
use honeypot_client::tries::{AnswerTry, OpenTry};
use honeypot_ui::checkbox::tick;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::tries::{self, Answered, Said, TryGroup, TryKey, TryRow};

/// Height of what is around the list, for a low window.
const AROUND: f32 = 220.;

#[derive(Default)]
pub struct ToTry {
    answered: Answered,
    /// Those whose answer is on its way: one at a time for each.
    busy: HashSet<TryKey>,
    /// The line whose "something is wrong" is open, and what is written there.
    wrong: Option<(OpenTry, Entity<InputState>)>,
    error: Option<String>,
}

/// The quiet entry of the Board; nothing when there is nothing to try.
pub fn entry(shell: &Shell, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let label = tries::entry(&shell.store.tries)?;
    let button = button_with_icon("board-to-try", AppIcon::ToTry, label, BtnKind::Ghost);
    Some(button.on_click(cx.listener(|this, _, _, cx| {
        this.to_try = Some(ToTry::default());
        cx.notify();
    })))
}

/// Escape: the field first, then the dialog.
pub fn close(shell: &mut Shell) -> bool {
    let Some(dialog) = shell.to_try.as_mut() else {
        return false;
    };
    if dialog.wrong.take().is_none() {
        shell.to_try = None;
    }
    true
}

/// `said`: `None` undoes the answer.
fn say(
    shell: &mut Shell,
    of: &OpenTry,
    said: Option<Said>,
    note: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let key = TryKey::of(of);
    let Some(dialog) = shell.to_try.as_mut() else {
        return;
    };
    if !dialog.busy.insert(key.clone()) {
        return;
    }
    dialog.error = None;
    let before = dialog.answered.said(&key);
    dialog.answered.say(of, said);
    let answer = AnswerTry {
        verdict: said.map(|said| match said {
            Said::Fine => TryVerdict::Ok,
            Said::Wrong(_) => TryVerdict::Ko,
        }),
        note,
        text: Some(of.text.clone()),
    };
    let (sent, of) = (key.clone(), of.clone());
    shell.call_to(
        shell.machine_of(&key.task),
        window,
        cx,
        // A refusal is said in the dialog, which covers the banner.
        move |client| Ok(client.answer_try(&sent.task, &sent.document, &sent.id, &answer)),
        move |shell, result, _, cx| {
            shell.store.refresh();
            if let Some(dialog) = shell.to_try.as_mut() {
                dialog.busy.remove(&key);
                match result {
                    Ok(kept) => dialog.answered.kept(&key, &kept),
                    Err(error) => {
                        dialog.answered.say(&of, before);
                        dialog.error = Some(error.to_string());
                    }
                }
            } else if let Err(error) = result {
                shell.store.error = Some(error.into());
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// Opens the field of "something is wrong", with the keyboard in it.
fn ask_wrong(shell: &mut Shell, of: &OpenTry, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.to_try.as_mut() else {
        return;
    };
    let field = cx.new(|cx| InputState::new(window, cx).placeholder(tr("tries.note")));
    cx.subscribe_in(&field, window, |shell: &mut Shell, _, event, window, cx| {
        if matches!(event, InputEvent::PressEnter { .. }) {
            send_wrong(shell, window, cx);
        }
    })
    .detach();
    field.focus_handle(cx).focus(window, cx);
    dialog.wrong = Some((of.clone(), field));
    cx.notify();
}

fn send_wrong(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let wrong = shell.to_try.as_mut().and_then(|d| d.wrong.take());
    let Some((of, field)) = wrong else {
        return;
    };
    let note = field.read(cx).value().trim().to_owned();
    let note = (!note.is_empty()).then_some(note);
    say(shell, &of, Some(Said::Wrong(None)), note, window, cx);
}

pub fn render(shell: &Shell, window: &Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.to_try.as_ref()?;
    let close = dialog_close("to-try-close", true).on_click(cx.listener(|this, _, _, cx| {
        this.to_try = None;
        cx.notify();
    }));
    let groups = tries::groups(&shell.store.tries, &dialog.answered);
    let empty = groups.is_empty().then(|| muted(tr("tries.empty")));
    let mut list = div()
        .id("to-try-list")
        .flex()
        .flex_col()
        .gap_5()
        .max_h((window.viewport_size().height - px(AROUND)).max(px(160.)))
        .overflow_y_scroll();
    for group in &groups {
        list = list.child(section(dialog, group, cx));
    }
    let error = dialog.error.clone();
    let panel = modal_panel(640.)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(dialog_title(tr("tries.title"), close))
                .child(muted(tr("tries.about"))),
        )
        .children(error.map(|error| div().text_color(c(theme::DANGER)).child(error)))
        .child(list.children(empty));
    Some(modal("to-try", panel))
}

fn section(dialog: &ToTry, group: &TryGroup, cx: &mut Context<Shell>) -> Div {
    let sign = match group.place {
        TryPlace::Phone => AppIcon::Phone,
        TryPlace::Computer => AppIcon::Machine,
        TryPlace::Other => AppIcon::ToTry,
    };
    let rows = group.rows.iter().map(|row| line(dialog, row, cx));
    div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .child(section_label_icon(sign, group.title.clone()))
        .children(rows)
}

/// A name for an element of the line of this try.
fn named(what: &str, key: &TryKey) -> SharedString {
    format!("try-{what}-{}-{}-{}", key.task, key.document, key.id).into()
}

fn line(dialog: &ToTry, row: &TryRow, cx: &mut Context<Shell>) -> Div {
    let key = TryKey::of(&row.of);
    let fine = row.said == Some(Said::Fine);
    let ticked = row.of.clone();
    let label = trf("tries.tick", &[("text", row.of.text.clone())]);
    let check =
        tick(named("tick", &key), label, fine).on_click(cx.listener(move |this, _, window, cx| {
            let said = (!fine).then_some(Said::Fine);
            say(this, &ticked, said, None, window, cx);
        }));
    let words = div()
        .text_color(c(match row.said {
            Some(_) => theme::TEXT_SUBTLE,
            None => theme::TEXT,
        }))
        .child(row.of.text.clone());
    let said = row.said.and_then(Said::words).map(muted);
    let of = row.of.clone();
    let action = match row.said {
        None => icon_button(
            named("wrong", &key),
            AppIcon::Wrong,
            tr("tries.not_right"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| ask_wrong(this, &of, window, cx))),
        Some(_) => icon_button(
            named("undo", &key),
            AppIcon::Rollback,
            tr("tries.undo"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| say(this, &of, None, None, window, cx))),
    };
    let field = dialog.wrong.as_ref();
    let field = field.filter(|(of, _)| TryKey::of(of) == key && row.said.is_none());
    div()
        .flex()
        .items_start()
        .gap_3()
        .py_1p5()
        .child(check)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(words)
                .child(task_link(&row.of, &key, cx))
                .children(said)
                .children(field.map(|(_, field)| wrong_form(field, cx))),
        )
        .child(action)
}

fn task_link(of: &OpenTry, key: &TryKey, cx: &mut Context<Shell>) -> Div {
    let task = of.task.clone();
    let link = focusable(
        div()
            .id(named("task", key))
            .min_w_0()
            .truncate()
            .rounded(theme::radius_tiny())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Link)
            .aria_label(of.task_title.clone())
            .hover(|s| s.text_color(c(theme::TEXT)).underline()),
    )
    .child(of.task_title.clone())
    .on_click(cx.listener(move |this, _, window, cx| {
        this.to_try = None;
        this.open_task(&task, window, cx);
    }));
    div()
        .flex()
        .min_w_0()
        .child(with_tooltip(link, tr("tries.open_task")))
}

fn wrong_form(field: &Entity<InputState>, cx: &mut Context<Shell>) -> Div {
    let input = Input::new(field).aria_label(tr("tries.note"));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .pt_2()
        .child(dictation::beside(field, input, cx))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button("try-wrong-send", tr("tries.send"), BtnKind::Primary)
                        .on_click(cx.listener(|this, _, window, cx| send_wrong(this, window, cx))),
                )
                .child(
                    button("try-wrong-cancel", tr("tries.cancel"), BtnKind::Ghost).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(dialog) = this.to_try.as_mut() {
                                dialog.wrong = None;
                            }
                            cx.notify();
                        }),
                    ),
                ),
        )
}

/// `to-try`, and `to-try-wrong`: one ticked, one that is wrong, and the field open on a third.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    shell.to_try = Some(ToTry::default());
    let open = shell.store.tries.clone();
    if let ("to-try-wrong", [first, second, third, ..]) = (name, open.as_slice()) {
        say(shell, first, Some(Said::Fine), None, window, cx);
        say(shell, second, Some(Said::Wrong(None)), None, window, cx);
        ask_wrong(shell, third, window, cx);
    }
    cx.notify();
}
