//! The name and the success criteria of a task already started: read as text, changed in place,
//! saved as they are typed.

use gpui_kit::component::input::{Escape, Input, InputEvent, Position, Textarea};
use gpui_kit::*;

use super::fields::lines;
use super::sync;
use crate::app::Shell;
use crate::dictation;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

// ---------------------------------------------------------------- the name

/// The name as typed, until the board has it.
pub fn name(shell: &Shell, task: &BoardTask, cx: &App) -> String {
    let st = &shell.prepare;
    let typed = st.title.read(cx).value().trim().to_owned();
    let ahead = typed != st.saved.title.trim() || st.saving;
    if st.task.as_ref() == Some(&task.id) && ahead && !typed.is_empty() {
        typed
    } else {
        task.title.clone()
    }
}

pub fn start_naming(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    sync(shell, task, window, cx);
    shell.prepare.naming = true;
    shell
        .prepare
        .title
        .update(cx, |input, cx| input.focus(window, cx));
    cx.notify();
}

/// The box of the name, while it is being changed.
pub fn name_input(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Option<Div> {
    let st = &shell.prepare;
    if !st.naming || st.task.as_ref() != Some(&task.id) {
        return None;
    }
    Some(
        div()
            .flex_1()
            .min_w_0()
            .on_action(cx.listener(|this, _: &Escape, window, cx| stop_naming(this, window, cx)))
            .child(dictation::beside(
                &st.title,
                Input::new(&st.title).aria_label(tr("ui.prepare.title")),
                cx,
            )),
    )
}

/// Enter, or a click elsewhere.
pub(super) fn end_naming(
    shell: &mut Shell,
    event: &InputEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if shell.prepare.naming && matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
        stop_naming(shell, window, cx);
    }
}

fn stop_naming(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.prepare;
    st.naming = false;
    // A task has a name: the old one comes back.
    if st.title.read(cx).value().trim().is_empty() {
        let saved = st.saved.title.clone();
        st.title
            .update(cx, |input, cx| input.set_value(saved, window, cx));
    }
    cx.notify();
}

// ---------------------------------------------------------------- the criteria

/// Opens the box of the criteria; `add`: on a new line.
fn start_listing(shell: &mut Shell, add: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.prepare;
    st.listing = true;
    st.criteria.update(cx, |input, cx| {
        let mut rows = lines(&input.value());
        if add && !rows.is_empty() {
            rows.push(String::new());
        }
        let last = rows.len().saturating_sub(1);
        let end = rows.last().map_or(0, |row| row.encode_utf16().count());
        input.set_value(rows.join("\n"), window, cx);
        input.set_cursor_position(Position::new(last as u32, end as u32), window, cx);
    });
    cx.notify();
}

/// Is the box of the criteria open?
pub fn writes_criteria(shell: &Shell) -> bool {
    shell.prepare.listing
}

/// A click elsewhere: the list shows again.
pub(super) fn end_listing(shell: &mut Shell, event: &InputEvent, cx: &mut Context<Shell>) {
    if shell.prepare.listing && matches!(event, InputEvent::Blur) {
        shell.prepare.listing = false;
        cx.notify();
    }
}

/// The success criteria: a list, or the box to change them. `None`: closed, and without any.
/// `head`: in the place of the title, what folds them.
pub fn criteria_section(
    shell: &mut Shell,
    task: &BoardTask,
    head: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let open = task.closed_at.is_none();
    let rows = if open {
        sync(shell, task, window, cx);
        lines(&shell.prepare.criteria.read(cx).value())
    } else {
        task.success_criteria.clone()
    };
    if !open && rows.is_empty() {
        return None;
    }
    let listing = open && shell.prepare.listing;
    let edit = (open && !listing && !rows.is_empty()).then(|| {
        icon_button(
            "criteria-edit",
            AppIcon::Edit,
            tr("ui.thread.request.edit_criteria"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| start_listing(this, false, window, cx)))
    });
    let section = div().flex().flex_col().gap_2().child(
        div()
            .flex()
            .items_center()
            .min_h(px(28.))
            .child(div().flex_1().min_w_0().child(head.unwrap_or_else(|| {
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.prepare.criteria"))
                    .into_any_element()
            })))
            .children(edit),
    );
    if listing {
        return Some(
            section.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .on_action(cx.listener(|this, _: &Escape, _, cx| {
                        this.prepare.listing = false;
                        cx.notify();
                    }))
                    .child(dictation::beside(
                        &shell.prepare.criteria,
                        Textarea::new(&shell.prepare.criteria)
                            .aria_label(tr("ui.prepare.criteria")),
                        cx,
                    ))
                    .child(muted(tr("ui.prepare.criteria_hint"))),
            ),
        );
    }
    let rows = rows.into_iter().map(|row| {
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .child(
                div()
                    .flex_none()
                    .mt(px(7.))
                    .size(px(8.))
                    .rounded_full()
                    .border_1()
                    .border_color(c(theme::TEXT_SUBTLE)),
            )
            .child(div().flex_1().min_w_0().child(row))
    });
    let add = open.then(|| {
        let label = tr("ui.thread.request.add_criterion");
        div().flex().child(
            focusable(
                div()
                    .id("criteria-add")
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(px(32.))
                    .rounded(theme::radius_small())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .cursor_pointer()
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .hover(|s| s.text_color(c(theme::TEXT)))
                    .on_click(
                        cx.listener(|this, _, window, cx| start_listing(this, true, window, cx)),
                    ),
            )
            .child(icon(AppIcon::Plus, ICON_SMALL))
            .child(label),
        )
    });
    Some(section.children(rows).children(add))
}
