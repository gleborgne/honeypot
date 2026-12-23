//! The Description panel: toolbar, preview, editor and empty state.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::input::Editor;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::editing::{discard, is_closed, save, saved_text, start_writing, sync};
use super::files::{image_of, strip};
use super::incoming::{incoming, take_drop};
use super::uploads::paste;
use super::{KEY_CONTEXT, Mode, SaveDescription};
use crate::app::Shell;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::images::Thumb;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};

/// A two-state icon toggle (Write / Preview).
fn toggle_button(
    id: &'static str,
    name: AppIcon,
    label: SharedString,
    selected: bool,
) -> Stateful<Div> {
    let button = icon_button(id, name, label, IconBtnKind::Ghost);
    if selected {
        button
            .bg(c(theme::SURFACE_MUTED))
            .text_color(c(theme::TEXT))
    } else {
        button
    }
}

fn toolbar(
    shell: &Shell,
    task: &TaskId,
    read_only: bool,
    dirty: bool,
    heading: Option<AnyElement>,
    cx: &mut Context<Shell>,
) -> Div {
    let st = &shell.description;
    let mut bar = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(40.));
    let titled = heading.is_some();
    bar = bar.children(heading);
    if read_only {
        return bar.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::Archive, ICON_SMALL))
                .child(tr("ui.description.read_only")),
        );
    }
    let write_task = task.clone();
    let modes = (!titled).then(|| {
        div()
            .flex()
            .items_center()
            .gap_0p5()
            .p_0p5()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER))
            .child(
                toggle_button(
                    "description-write",
                    AppIcon::Edit,
                    tr("ui.description.write"),
                    st.mode == Mode::Write,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    start_writing(this, &write_task, window, cx)
                })),
            )
            .child(
                toggle_button(
                    "description-preview",
                    AppIcon::Preview,
                    tr("ui.description.preview"),
                    st.mode == Mode::Preview,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.description.mode = Mode::Preview;
                    cx.notify();
                })),
            )
    });
    bar = bar.children(modes);
    if st.mode == Mode::Write {
        bar = bar.child(
            div()
                .min_w_0()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.description.hint")),
        );
    }
    bar = bar.child(div().flex_1());
    if st.saving {
        bar = bar.child(muted(tr("ui.description.saving")));
    } else if dirty {
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(unsaved_dot())
                .child(tr("ui.description.unsaved")),
        );
    }
    if st.editing {
        bar = bar.child(
            icon_button(
                "description-discard",
                AppIcon::Discard,
                tr("ui.description.revert"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| discard(this, window, cx))),
        );
        bar = bar.child(if dirty && !st.saving {
            icon_button(
                "description-save",
                AppIcon::Save,
                tr("ui.description.save"),
                IconBtnKind::Ghost,
            )
            .text_color(c(theme::TEXT))
            .on_click(cx.listener(|this, _, window, cx| save(this, window, cx)))
        } else {
            icon_button_disabled("description-save", AppIcon::Save, tr("ui.description.save"))
        });
    }
    if titled && st.mode == Mode::Preview {
        let task = task.clone();
        bar = bar.child(
            icon_button(
                "description-write",
                AppIcon::Edit,
                tr("ui.description.write"),
                IconBtnKind::Ghost,
            )
            .on_click(
                cx.listener(move |this, _, window, cx| start_writing(this, &task, window, cx)),
            ),
        );
    }
    bar
}

/// The small dot of unsaved changes (a div, never a glyph).
pub fn unsaved_dot() -> Div {
    div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .bg(c(theme::WRITE))
}

/// The rendered Markdown, images inline.
pub(super) fn preview(shell: &Shell, project: &ProjectId, task: &TaskId, text: &str) -> AnyElement {
    let mut images: HashMap<String, Arc<Image>> = HashMap::new();
    for file in model::referenced_files(text) {
        let image = match image_of(shell, project, task, &file) {
            Thumb::Ready(image) => image,
            Thumb::Loading | Thumb::Failed => shell.description.blank.clone(),
        };
        images.insert(
            format!("./{}{file}", model::ATTACHMENTS_DIR),
            Arc::clone(&image),
        );
        images.insert(format!("{}{file}", model::ATTACHMENTS_DIR), image);
    }
    markdown("description-preview", text.to_owned())
        .selectable(true)
        .image_source(move |uri: &SharedUri| match images.get(uri.as_ref()) {
            Some(image) => ImageSource::from(Arc::clone(image)),
            None => ImageSource::from(uri.clone()),
        })
        .text_size(px(theme::TEXT_BODY))
        .into_any_element()
}

/// The invitation shown when the task has no description.
fn empty(task: &TaskId, read_only: bool, cx: &mut Context<Shell>) -> Div {
    let task = task.clone();
    let mut column = div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .py_8()
        .child(icon_colored(
            AppIcon::FileRead,
            ICON_EMPTY,
            theme::TEXT_SUBTLE,
        ))
        .child(
            div()
                .max_w(px(420.))
                .text_center()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.description.empty")),
        );
    if !read_only {
        column = column.child(
            button_with_icon(
                "description-start",
                AppIcon::Edit,
                tr("ui.description.start"),
                BtnKind::Secondary,
            )
            .on_click(
                cx.listener(move |this, _, window, cx| start_writing(this, &task, window, cx)),
            ),
        );
    }
    column
}

/// The Description panel of a task, as tall as its text: the page around it scrolls. With a
/// `heading`, a single pencil at its right replaces the choice between writing and reading.
pub fn panel(
    shell: &mut Shell,
    card: &TaskCard,
    heading: Option<AnyElement>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let task = card.id.clone();
    let project = card.project.clone();
    sync(shell, &task, window, cx);
    let read_only = is_closed(shell, &task);
    if read_only && shell.description.editing {
        shell.description.editing = false;
        shell.description.mode = Mode::Preview;
    }
    let st = &shell.description;
    let draft = st.editor.read(cx).value().to_string();
    let dirty = st.editing && model::is_dirty(&st.base, &draft);
    let saved = saved_text(shell, &task);
    let shown = if st.editing {
        Some(draft.clone())
    } else {
        saved
    };
    let body: AnyElement = match (st.mode, &shown) {
        (Mode::Write, _) if st.editing => {
            let weak = cx.weak_entity();
            let editor = Editor::new(&st.editor)
                .aria_label(tr("ui.new_task.description"))
                .on_paste(move |item, window, app| {
                    let images = incoming(item);
                    if images.is_empty() {
                        return false;
                    }
                    // After the paste action: the editor is still busy with it.
                    let weak = weak.clone();
                    window.defer(app, move |window, app| {
                        let _ = weak.update(app, |shell, cx| paste(shell, images, window, cx));
                    });
                    true
                });
            div()
                .flex_1()
                .min_h(px(96.))
                .flex()
                .flex_col()
                .child(editor.h(px(340.)))
                .into_any_element()
        }
        (_, None) => muted(tr("ui.catalog.loading")).into_any_element(),
        (_, Some(text)) if text.trim().is_empty() => empty(&task, read_only, cx).into_any_element(),
        (_, Some(text)) => preview(shell, &project, &task, text),
    };
    let strip = strip(shell, &project, &task, read_only, cx);
    let toolbar = toolbar(shell, &task, read_only, dirty, heading, cx);
    let mut root = div()
        .id("description")
        .key_context(KEY_CONTEXT)
        .on_action(cx.listener(|this, _: &SaveDescription, window, cx| save(this, window, cx)))
        .flex()
        .flex_col()
        .gap_3()
        .min_h_0();
    if !read_only {
        root = root
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(c(theme::SURFACE_SOFT)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                take_drop(this, paths, paste, window, cx)
            }));
    }
    root = root.child(toolbar).child(body).children(strip);
    root.into_any_element()
}

/// Demo: opens the editor on the selected task's description.
pub fn demo_write(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    sync(shell, task, window, cx);
    // The task's details may not be loaded yet: read the text now (the mock answers at once).
    let text = shell
        .store
        .client
        .task_fields(task)
        .map(|f| f.description)
        .unwrap_or_default();
    let st = &mut shell.description;
    st.editing = true;
    st.base = text.clone();
    st.editor.update(cx, |e, cx| e.set_value(text, window, cx));
    start_writing(shell, task, window, cx);
}
