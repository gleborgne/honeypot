//! Writing a Markdown file in its tab: the editor, its preview, Ctrl+S, and what happens when an
//! agent changed the file meanwhile. What is written stays in the tab until it is saved or
//! dropped on purpose: closing the tab asks first.

use gpui_kit::component::input::{Editor, EditorState, InputEvent};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::page_parts::PAGE_SIDE;
use super::panes::change;
use super::terminal;
use crate::app::{Shell, primary};
use crate::screens::description::{spawn, unsaved_dot};
use honeypot_client::{ClientError, FileContent};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::markdown_file::{for_editor, for_file};
use honeypot_view::tabs::Tab;

actions!(task_file, [SaveFile]);

const KEY_CONTEXT: &str = "TaskFile";

/// Ctrl+S (Cmd+S) saves the file being written.
pub(super) fn key_bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new(primary!("s"), SaveFile, Some(KEY_CONTEXT))]
}

/// A file being written.
pub struct Draft {
    editor: Entity<EditorState>,
    /// The text of the file the draft started from.
    base: String,
    /// The text the last save replaced: the service may still answer it for a moment.
    before: Option<String>,
    preview: bool,
    saving: bool,
    /// The service refused to save over a text the human did not see.
    refused: bool,
}

impl Draft {
    /// What to save.
    fn text(&self, cx: &App) -> String {
        for_file(&self.base, &self.editor.read(cx).value())
    }

    fn is_dirty(&self, cx: &App) -> bool {
        self.text(cx) != self.base
    }

    /// Someone else changed the file since the draft started.
    fn is_behind(&self, content: &FileContent) -> bool {
        match content {
            FileContent::Text { text } => {
                self.refused || (*text != self.base && Some(text) != self.before.as_ref())
            }
            _ => true,
        }
    }
}

/// Asked before losing what is written.
pub struct Leaving {
    tab: Tab,
    /// Close the tab too, not only the editor.
    close: bool,
}

fn draft<'a>(shell: &'a Shell, tab: &Tab) -> Option<&'a Draft> {
    shell.thread.page(tab).draft.as_ref()
}

fn draft_mut<'a>(shell: &'a mut Shell, tab: &Tab) -> Option<&'a mut Draft> {
    shell.thread.page_mut(tab).draft.as_mut()
}

pub(super) fn is_dirty(shell: &Shell, tab: &Tab, cx: &App) -> bool {
    draft(shell, tab).is_some_and(|d| d.is_dirty(cx))
}

/// The text to show as a page; `None`: the editor is on screen.
pub(super) fn preview(draft: &Draft, cx: &App) -> Option<String> {
    draft
        .preview
        .then(|| draft.editor.read(cx).value().to_string())
}

/// Opens the editor on the text of the file.
pub(super) fn start(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(text) = shell.thread.page(tab).source.text().map(str::to_owned) else {
        return;
    };
    let shown = for_editor(&text);
    let editor = cx.new(|cx| {
        EditorState::new(window, cx)
            .language("markdown")
            .line_number(false)
            .soft_wrap(true)
            .default_value(shown)
    });
    // Typing redraws the marks of unsaved changes.
    cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    editor.update(cx, |e, cx| e.focus(window, cx));
    shell.thread.page_mut(tab).draft = Some(Draft {
        editor,
        base: text,
        before: None,
        preview: false,
        saving: false,
        refused: false,
    });
    cx.notify();
}

/// Puts the text of the file in the editor, in place of what was there.
fn take_new(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(text) = shell.thread.page(tab).source.text().map(str::to_owned) else {
        return;
    };
    let Some(draft) = draft_mut(shell, tab) else {
        return;
    };
    let shown = for_editor(&text);
    draft.base = text;
    draft.before = None;
    draft.refused = false;
    draft
        .editor
        .update(cx, |e, cx| e.set_value(shown, window, cx));
    cx.notify();
}

/// The file changed and nothing is written yet: the editor follows it.
pub(super) fn follow(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let page = shell.thread.page(tab);
    let (Some(draft), Some(content @ FileContent::Text { .. })) =
        (&page.draft, page.source.content())
    else {
        return;
    };
    if !draft.saving && draft.is_behind(content) && !draft.is_dirty(cx) {
        take_new(shell, tab, window, cx);
    }
}

/// Saves over the version the human has seen now, whatever it holds.
fn keep_mine(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(text) = shell.thread.page(tab).source.text().map(str::to_owned) else {
        return;
    };
    if let Some(draft) = draft_mut(shell, tab) {
        // The text of the editor stays; only what it is compared with changes.
        draft.base = text;
        draft.before = None;
        draft.refused = false;
        save(shell, tab, None, window, cx);
    }
}

/// Saves the file; `then`: leaves the editor (`true`: closes the tab) once it is saved.
fn save(
    shell: &mut Shell,
    tab: &Tab,
    then: Option<bool>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (Some(task), Tab::File { place, path }) = (shell.thread.task.clone(), tab) else {
        return;
    };
    let Some(draft) = draft_mut(shell, tab) else {
        return;
    };
    if draft.saving || !draft.is_dirty(cx) {
        return;
    }
    draft.saving = true;
    cx.notify();
    let (was, text) = (draft.base.clone(), draft.text(cx));
    let (sent, place, path) = (text.clone(), place.clone(), path.clone());
    let (to, tab) = (task.clone(), tab.clone());
    spawn(
        shell,
        window,
        cx,
        move |client| client.save_file(&to, &place, &path, &was, &sent),
        move |shell, result, _, cx| saved(shell, &task, &tab, text, then, result, cx),
    );
}

fn saved(
    shell: &mut Shell,
    task: &TaskId,
    tab: &Tab,
    text: String,
    then: Option<bool>,
    result: Result<(), ClientError>,
    cx: &mut Context<Shell>,
) {
    cx.notify();
    let here = shell.thread.task.as_ref() == Some(task);
    // The tab may be closed, or another task open.
    let Some(draft) = shell
        .thread
        .page_of(task, tab)
        .and_then(|page| page.draft.as_mut())
    else {
        if let Err(error) = result {
            shell.store.error = Some(error.into());
        }
        return;
    };
    draft.saving = false;
    match result {
        Ok(()) => {
            draft.before = Some(std::mem::replace(&mut draft.base, text));
            // Typed while saving: the editor stays open on the newer text.
            if let Some(close) = then
                && here
                && !draft.is_dirty(cx)
            {
                leave(shell, tab, close, cx);
            }
        }
        Err(ClientError::Api { code, .. }) if code == "file_changed" => draft.refused = true,
        Err(error) => shell.store.error = Some(error.into()),
    }
}

fn leave(shell: &mut Shell, tab: &Tab, close: bool, cx: &mut Context<Shell>) {
    shell.thread.page_mut(tab).draft = None;
    if close {
        change(shell, |tabs| tabs.close(tab), cx);
    }
    cx.notify();
}

/// Leaves the editor, or asks first when something is not saved.
fn ask_leave(
    shell: &mut Shell,
    tab: &Tab,
    close: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if !is_dirty(shell, tab, cx) {
        leave(shell, tab, close, cx);
        return;
    }
    shell.thread.leaving = Some(Leaving {
        tab: tab.clone(),
        close,
    });
    // The keys go to the question, not to the text under it.
    window.focus(&shell.thread.focus, cx);
    cx.notify();
}

/// Closes a tab, whatever it shows.
pub(super) fn close_tab(
    shell: &mut Shell,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if draft(shell, tab).is_some() {
        ask_leave(shell, tab, true, window, cx);
    } else if matches!(tab, Tab::Terminal { .. }) {
        terminal::close(shell, tab, cx);
    } else {
        change(shell, |tabs| tabs.close(tab), cx);
    }
}

/// Back to the text, nothing lost.
fn write_on(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    shell.thread.leaving = None;
    if let Some(draft) = draft(shell, tab) {
        let editor = draft.editor.clone();
        editor.update(cx, |e, cx| e.focus(window, cx));
    }
    cx.notify();
}

/// "Save this file?" over the window.
pub fn leave_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let Leaving { tab, close } = shell.thread.leaving.as_ref()?;
    let Tab::File { path, .. } = tab else {
        return None;
    };
    let name = path.rsplit('/').next().unwrap_or(path).to_owned();
    let (crossed, stayed) = (tab.clone(), tab.clone());
    let (dropped, kept, close) = (tab.clone(), tab.clone(), *close);
    let panel = modal_panel(520.)
        .child(dialog_title(
            trf("ui.thread.file.leave.title", &[("name", name)]),
            dialog_close("file-leave-x", true).on_click(
                cx.listener(move |this, _, window, cx| write_on(this, &crossed, window, cx)),
            ),
        ))
        .child(div().child(tr("ui.thread.file.leave.body")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "file-leave-back",
                        tr("ui.thread.file.leave.back"),
                        BtnKind::Ghost,
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| write_on(this, &stayed, window, cx)),
                    ),
                )
                .child(
                    button(
                        "file-leave-drop",
                        tr("ui.thread.file.leave.drop"),
                        BtnKind::Danger,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.thread.leaving = None;
                        leave(this, &dropped, close, cx);
                    })),
                )
                .child(
                    button_with_icon(
                        "file-leave-save",
                        AppIcon::Save,
                        tr("ui.thread.file.save"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.thread.leaving = None;
                        save(this, &kept, Some(close), window, cx);
                    })),
                ),
        );
    Some(modal("file-leave", panel))
}

/// The buttons of the head of the page while the file is written.
pub(super) fn controls(tab: &Tab, draft: &Draft, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let dirty = draft.is_dirty(cx);
    let state = if draft.saving {
        Some(muted(tr("ui.thread.file.saving")))
    } else {
        dirty.then(|| {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(unsaved_dot())
                .child(tr("ui.thread.file.unsaved"))
        })
    };
    let (shown, stopped, kept) = (tab.clone(), tab.clone(), tab.clone());
    let switch = segmented(
        "file-write",
        draft.preview,
        &[
            (false, AppIcon::Edit, tr("ui.thread.file.write")),
            (true, AppIcon::Preview, tr("ui.thread.file.preview")),
        ],
        cx,
        move |this: &mut Shell, preview, window, cx| {
            if let Some(draft) = draft_mut(this, &shown) {
                draft.preview = preview;
                if !preview {
                    let editor = draft.editor.clone();
                    editor.update(cx, |e, cx| e.focus(window, cx));
                }
            }
            cx.notify();
        },
    );
    let stop = button("file-stop", tr("ui.thread.file.stop"), BtnKind::Secondary).on_click(
        cx.listener(move |this, _, window, cx| {
            ask_leave(this, &stopped, false, window, cx);
        }),
    );
    let keep = button_with_icon(
        "file-save",
        AppIcon::Save,
        tr("ui.thread.file.save"),
        BtnKind::Primary,
    );
    let keep = if dirty && !draft.saving {
        keep.on_click(cx.listener(move |this, _, window, cx| save(this, &kept, None, window, cx)))
    } else {
        disabled(keep)
    };
    let mut all: Vec<AnyElement> = state
        .map(IntoElement::into_any_element)
        .into_iter()
        .collect();
    all.push(switch.into_any_element());
    all.push(stop.into_any_element());
    all.push(keep.into_any_element());
    all
}

/// Someone changed the file meanwhile: which text wins?
pub(super) fn conflict(
    tab: &Tab,
    draft: &Draft,
    content: &FileContent,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if draft.saving || !draft.is_behind(content) {
        return None;
    }
    let bar = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_2()
        .px(px(PAGE_SIDE))
        .py(px(10.))
        .bg(theme::accent_soft())
        .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
        .child(icon(AppIcon::CircleAlert, ICON));
    let say = |key| div().flex_1().min_w(px(240.)).child(tr(key));
    if !matches!(content, FileContent::Text { .. }) {
        return Some(bar.child(say("ui.thread.file.conflict_gone")));
    }
    let (new, mine) = (tab.clone(), tab.clone());
    Some(
        bar.child(say("ui.thread.file.conflict"))
            .child(
                button(
                    "file-take-new",
                    tr("ui.thread.file.take_new"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| take_new(this, &new, window, cx))),
            )
            .child(
                button(
                    "file-keep-mine",
                    tr("ui.thread.file.keep_mine"),
                    BtnKind::Secondary,
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| keep_mine(this, &mine, window, cx)),
                ),
            ),
    )
}

/// The text field, as tall as the page.
pub(super) fn field(draft: &Draft, path: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .px(px(PAGE_SIDE - 12.))
        .py_2()
        .child(
            Editor::new(&draft.editor)
                .aria_label(path.to_owned())
                .bordered(false)
                .h(relative(1.)),
        )
}

/// Ctrl+S, from anywhere in the page of the file.
pub(super) fn on_keys(page: Div, tab: &Tab, cx: &mut Context<Shell>) -> Div {
    let tab = tab.clone();
    page.key_context(KEY_CONTEXT)
        .on_action(cx.listener(move |this, _: &SaveFile, window, cx| {
            save(this, &tab, None, window, cx);
        }))
}

/// A few words more in the open file (`--screen thread-file-edit`).
pub(super) fn demo_write(
    shell: &mut Shell,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    start(shell, tab, window, cx);
    if let Some(draft) = draft_mut(shell, tab) {
        let text = format!("{}- [ ] Relire les chiffres\n", for_editor(&draft.base));
        draft
            .editor
            .update(cx, |e, cx| e.set_value(text, window, cx));
    }
}

/// An agent changes the file being written (`--screen thread-file-conflict`).
pub(super) fn demo_conflict(
    shell: &mut Shell,
    tab: &Tab,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (Some(task), Tab::File { place, path }) = (shell.thread.task.clone(), tab) else {
        return;
    };
    let Some(was) = draft(shell, tab).map(|draft| draft.base.clone()) else {
        return;
    };
    let (place, path) = (place.clone(), path.clone());
    let text = was.replace("0,4 s", "0,3 s");
    spawn(
        shell,
        window,
        cx,
        move |client| client.save_file(&task, &place, &path, &was, &text),
        |_, _, _, cx| cx.notify(),
    );
}
