//! The files of a task: thumbnails, chips and the failures box.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::deletion::ask_delete;
use super::{Mode, Upload};
use crate::app::Shell;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::images::Thumb;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// The image to draw for a task file: the pasted bytes first, else the fetched copy.
pub(super) fn image_of(shell: &Shell, project: &ProjectId, task: &TaskId, file: &str) -> Thumb {
    if let Some(image) = shell
        .description
        .local
        .get(&(task.clone(), file.to_owned()))
    {
        return Thumb::Ready(Arc::clone(image));
    }
    let media_type = viewmodel::image_media_type(file).unwrap_or("image/png");
    shell.store.at(task).thumbs.get(
        &AttachmentSource::Task(project.clone(), task.clone()),
        file,
        media_type,
    )
}

/// One file of the strip: its thumbnail or an icon, its name, its delete button.
fn tile(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    file: &str,
    writing: bool,
    read_only: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let image = viewmodel::image_media_type(file).is_some();
    let thumb = image.then(|| image_of(shell, project, task, file));
    let label = if writing {
        trf("ui.description.insert", &[("file", file.to_owned())])
    } else if image {
        trf("ui.description.open", &[("file", file.to_owned())])
    } else {
        file.to_owned().into()
    };
    let lines = vec![label.clone()];
    let large = match &thumb {
        Some(Thumb::Ready(image)) => Some(Arc::clone(image)),
        _ => None,
    };
    let link_file = file.to_owned();
    let picture = div()
        .id(SharedString::from(format!("description-image-{file}")))
        .flex()
        .items_center()
        .justify_center()
        .size(px(72.))
        .overflow_hidden()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_MUTED))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            if this.description.editing && this.description.mode == Mode::Write {
                let link = model::image_link(&link_file);
                this.description.editor.insert_line(&link, window, cx);
                this.description.editor.focus(window, cx);
            } else if let Some(image) = large.clone() {
                this.lightbox = Some(image);
            }
            cx.notify();
        }))
        .child(match thumb {
            Some(Thumb::Ready(image)) => img(image)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Some(Thumb::Loading) => div().into_any_element(),
            None => icon_colored(AppIcon::FileRead, 22., theme::TEXT_SUBTLE).into_any_element(),
            Some(Thumb::Failed) => {
                icon_colored(AppIcon::ImageMissing, ICON, theme::TEXT_SUBTLE).into_any_element()
            }
        });
    let picture = with_tooltip_lines(focusable(picture), lines);
    let caption = div()
        .w(px(72.))
        .truncate()
        .text_size(theme::text_tiny())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(file.to_owned());
    let mut framed = div().relative().child(picture);
    if !read_only {
        let (task, file) = (task.clone(), file.to_owned());
        framed = framed.child(
            div().absolute().top(px(-6.)).right(px(-6.)).child(
                icon_button(
                    SharedString::from(format!("description-delete-{file}")),
                    AppIcon::Trash,
                    tr("ui.description.delete"),
                    IconBtnKind::Danger,
                )
                .size(px(24.))
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER))
                .on_click(cx.listener(move |this, _, _, cx| {
                    // The button sits over the thumbnail: its click is not the thumbnail's.
                    cx.stop_propagation();
                    ask_delete(this, &task, &file, cx);
                })),
            ),
        );
    }
    div().flex().flex_col().gap_1().child(framed).child(caption)
}

/// The files that did not reach the task, until the human closes the box.
pub fn failures_box(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Option<Div> {
    let failures: Vec<&String> = shell
        .description
        .failures
        .iter()
        .filter(|(t, _)| t == task)
        .map(|(_, m)| m)
        .collect();
    if failures.is_empty() {
        return None;
    }
    let mut lines = div().flex().flex_col().flex_1().min_w_0().gap_0p5();
    for failure in failures {
        lines = lines.child(failure.clone());
    }
    let task = task.clone();
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .text_size(theme::text_secondary())
            .child(icon(AppIcon::CircleAlert, ICON))
            .child(lines)
            .child(
                icon_button(
                    "description-failures-dismiss",
                    AppIcon::Close,
                    tr("ui.description.dismiss"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.description.failures.retain(|(t, _)| t != &task);
                    cx.notify();
                })),
            ),
    )
}

/// One file as a chip: a small picture for an image, else an icon, then its name. The caller
/// adds the click and the remove button.
pub fn file_chip(id: impl Into<ElementId>, name: &str, image: Option<Arc<Image>>) -> Stateful<Div> {
    let chip = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .pr_1()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .font_family(theme::mono())
        .text_size(theme::text_secondary());
    let chip = match image {
        Some(image) => chip.py(px(5.)).pl(px(6.)).child(
            div()
                .w(px(78.))
                .h(px(50.))
                .flex_none()
                .overflow_hidden()
                .rounded(theme::radius_tiny())
                .border_1()
                .border_color(c(theme::BORDER))
                .child(img(image).size_full().object_fit(ObjectFit::Cover)),
        ),
        None => chip
            .h(px(34.))
            .pl(px(10.))
            .child(icon(AppIcon::FileRead, ICON_SMALL)),
    };
    chip.child(div().max_w(px(260.)).truncate().child(name.to_owned()))
}

/// The files of a task as chips, those on their way included; a click shows an image in large.
pub fn chips(
    shell: &Shell,
    card: &honeypot_client::board::BoardTask,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let (project, task) = (&crate::screens::close_task::project_of(card), &card.id);
    let listed = given(shell, project, task);
    let mut out = Vec::new();
    for attachment in &listed {
        let file = attachment.file.clone();
        let image = viewmodel::image_media_type(&file).and_then(|_| {
            match image_of(shell, project, task, &file) {
                Thumb::Ready(image) => Some(image),
                _ => None,
            }
        });
        let large = image.clone();
        let mut chip = file_chip(SharedString::from(format!("file-{file}")), &file, image);
        if let Some(large) = large {
            chip = focusable(chip)
                .role(Role::Button)
                .aria_label(tr("ui.document.open.image"))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.lightbox = Some(large.clone());
                    cx.notify();
                }));
        }
        let task = task.clone();
        out.push(
            chip.child(
                icon_button(
                    SharedString::from(format!("file-remove-{file}")),
                    AppIcon::Close,
                    tr("ui.files.remove"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    ask_delete(this, &task, &file, cx);
                })),
            )
            .into_any_element(),
        );
    }
    let on_their_way = shell
        .description
        .uploads
        .iter()
        .filter(|u| &u.task == task && !listed.iter().any(|a| a.file == u.file));
    for upload in on_their_way {
        let image = shell
            .description
            .local
            .get(&(task.clone(), upload.file.clone()))
            .cloned();
        let id = SharedString::from(format!("file-sending-{}", upload.file));
        out.push(
            file_chip(id.clone(), &upload.file, image)
                .pr_2()
                .opacity(0.7)
                .child(spinner(format!("{id}-spin")))
                .into_any_element(),
        );
    }
    out
}

/// The files given with the request: those of its points show with them.
fn given(shell: &Shell, project: &ProjectId, task: &TaskId) -> Vec<TaskAttachment> {
    let mut files = shell
        .store
        .at(task)
        .client
        .task_attachments(project, task)
        .unwrap_or_default();
    files.retain(|a| !a.file.starts_with(model::POINT_FILE));
    files
}

/// The files of the task, with the uploads in progress and the failures. When it is read, the
/// pictures `text` shows are not shown again.
pub(super) fn strip(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    text: &str,
    read_only: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let st = &shell.description;
    let writing = st.editing && st.mode == Mode::Write;
    let mut listed = given(shell, project, task);
    if !writing {
        listed.retain(|a| !model::is_referenced(text, &a.file));
    }
    let uploading: Vec<&Upload> = st.uploads.iter().filter(|u| &u.task == task).collect();
    let failures = failures_box(shell, task, cx);
    if listed.is_empty() && uploading.is_empty() && failures.is_none() {
        return None;
    }
    let mut column = div().flex().flex_col().gap_2().flex_none();
    for upload in &uploading {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::ImageUpload, ICON_SMALL))
                .child(trf(
                    "ui.description.uploading",
                    &[("file", upload.file.clone())],
                )),
        );
    }
    column = column.children(failures);
    if !listed.is_empty() {
        let mut tiles = div().flex().flex_wrap().gap_3().pt_1p5();
        for attachment in &listed {
            tiles = tiles.child(tile(
                shell,
                project,
                task,
                &attachment.file,
                writing,
                read_only,
                cx,
            ));
        }
        column = column
            .child(section_label(format!(
                "{} · {}",
                tr("ui.description.images"),
                listed.len()
            )))
            .child(tiles);
    }
    Some(column)
}

/// Every task link contains a slash, even when the link spans several rope chunks.
/// Avoid flattening the draft and parsing links on the common path without files.
pub fn page_pictures(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    page: &honeypot_ui::markdown_box::MarkdownBox,
    cx: &App,
) -> HashMap<String, Arc<Image>> {
    page_pictures_but(shell, project, task, page, |_| false, cx)
}

/// The same, without asking the service for the files `skip` names.
pub fn page_pictures_but(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    page: &honeypot_ui::markdown_box::MarkdownBox,
    skip: impl Fn(&str) -> bool,
    cx: &App,
) -> HashMap<String, Arc<Image>> {
    let text = page.editor().read(cx).text();
    if !text.chunks().any(|chunk| chunk.contains('/')) {
        return HashMap::new();
    }
    let files = model::referenced_files(&text.to_string()).into_iter();
    ready(shell, project, task, files.filter(|file| !skip(file)))
}

/// The pictures a text shows, those already there, by file name.
pub fn pictures(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    text: &str,
) -> HashMap<String, Arc<Image>> {
    ready(shell, project, task, model::referenced_files(text))
}

fn ready(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    files: impl IntoIterator<Item = String>,
) -> HashMap<String, Arc<Image>> {
    files
        .into_iter()
        .filter_map(|file| match image_of(shell, project, task, &file) {
            Thumb::Ready(image) => Some((file, image)),
            Thumb::Loading | Thumb::Failed => None,
        })
        .collect()
}
