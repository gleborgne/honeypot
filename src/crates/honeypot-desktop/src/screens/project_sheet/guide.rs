//! The instructions of the project (its `AGENTS.md`), read and written in the sheet.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;

use super::{Open, loading, parts, words_of};
use crate::app::Shell;
use crate::screens::project_form::field_error;
use honeypot_client::config::WriteOutcome;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

pub(super) struct GuideEdit {
    input: Entity<TextareaState>,
    before: String,
    /// The file the words were written from.
    hash: Option<String>,
    saving: bool,
    error: Option<SharedString>,
    /// The file changed meanwhile: what it is now.
    conflict: Option<Option<String>>,
}

impl GuideEdit {
    pub(super) fn changed(&self, cx: &App) -> bool {
        self.input.read(cx).value() != self.before.as_str()
    }
}

fn start(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.sheets.open.as_mut() else {
        return;
    };
    let Some(file) = open.file.as_ref() else {
        return;
    };
    let text = file.prompt.text.replace("\r\n", "\n");
    let shown = text.clone();
    let input = cx.new(|cx| {
        let mut input = TextareaState::new(window, cx).auto_grow(8, 18);
        input.set_value(shown, window, cx);
        input
    });
    cx.subscribe_in(
        &input,
        window,
        |_: &mut Shell, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    input.update(cx, |input, cx| input.focus(window, cx));
    open.guide = Some(GuideEdit {
        input,
        before: text,
        hash: file.prompt.hash.clone(),
        saving: false,
        error: None,
        conflict: None,
    });
    cx.notify();
}

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.sheets.open.as_mut() else {
        return;
    };
    let project = open.project.clone();
    let Some(edit) = open.guide.as_mut().filter(|edit| !edit.saving) else {
        return;
    };
    // Asked again after a conflict: over what the file is now.
    let hash = edit.conflict.take().unwrap_or_else(|| edit.hash.clone());
    let text = edit.input.read(cx).value().to_string();
    edit.saving = true;
    edit.error = None;
    cx.notify();
    let of = project.clone();
    shell.call(
        window,
        cx,
        move |client| {
            let outcome = client.save_project_prompt(&project, hash.as_deref(), &text);
            Ok((outcome, client.project_config(&project).ok()))
        },
        move |shell, (outcome, file), _, cx| {
            let open = shell.sheets.open.as_mut();
            let Some(open) = open.filter(|open| open.project == of) else {
                return;
            };
            if file.is_some() {
                open.file = file;
            }
            let Some(edit) = open.guide.as_mut() else {
                return;
            };
            edit.saving = false;
            match outcome {
                Ok(WriteOutcome::Saved(_)) => open.guide = None,
                Ok(WriteOutcome::Conflict { current_hash }) => edit.conflict = Some(current_hash),
                Ok(WriteOutcome::Invalid(found)) => {
                    edit.error = found.first().map(|found| found.text().into());
                }
                Err(error) => edit.error = Some(words_of(error).into()),
            }
            cx.notify();
        },
    );
}

fn stop(shell: &mut Shell, cx: &mut Context<Shell>) {
    if let Some(open) = shell.sheets.open.as_mut() {
        open.guide = None;
    }
    cx.notify();
}

pub(super) fn render(open: &Open, cx: &mut Context<Shell>) -> Div {
    let part = parts::part(parts::title(tr("ui.sheet.memory.guide")));
    if let Some(edit) = &open.guide {
        return part.child(editor(edit, cx));
    }
    let Some(file) = &open.file else {
        return part.child(loading());
    };
    let edit = icon_button(
        "sheet-guide-edit",
        AppIcon::Edit,
        tr("ui.sheet.memory.guide.edit"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, window, cx| start(this, window, cx)));
    let text = file.prompt.text.trim();
    let words = if text.is_empty() {
        muted(tr("ui.sheet.memory.guide.none"))
    } else {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .line_clamp(6)
            .child(text.to_owned())
    };
    part.child(
        parts::line(false)
            .flex_nowrap()
            .items_start()
            .child(words.flex_1().min_w_0())
            .child(edit),
    )
}

fn editor(edit: &GuideEdit, cx: &mut Context<Shell>) -> Div {
    let label = tr("ui.sheet.memory.guide");
    let field = Textarea::new(&edit.input).aria_label(label);
    let cancel = button(
        "sheet-guide-cancel",
        tr("ui.sheet.cancel"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, _, cx| stop(this, cx)));
    let mut buttons = div().flex().flex_wrap().items_center().gap_2();
    buttons = buttons.child(muted(tr("ui.sheet.memory.guide.help")).flex_1());
    let box_ = div().flex().flex_col().gap_2().child(field);
    if edit.conflict.is_some() {
        // The file read after the refusal is what `start` takes.
        let take = button(
            "sheet-guide-reload",
            tr("ui.sheet.memory.guide.reload"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| start(this, window, cx)));
        let over = button(
            "sheet-guide-over",
            tr("ui.sheet.memory.guide.over"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|this, _, window, cx| save(this, window, cx)));
        return box_
            .child(field_error(tr("ui.sheet.memory.guide.conflict")))
            .child(buttons.child(cancel).child(take).child(over));
    }
    let go = button("sheet-guide-save", tr("ui.sheet.save"), BtnKind::Primary);
    let go = parts::when_free(
        go,
        edit.saving || !edit.changed(cx),
        cx.listener(|this, _, window, cx| save(this, window, cx)),
    );
    box_.children(edit.error.clone().map(field_error))
        .child(buttons.child(cancel).child(go))
}
