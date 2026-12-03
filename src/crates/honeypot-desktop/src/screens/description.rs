//! The Description of a task (DESIGN.md "Task description"): Markdown read as a page, or
//! written in an editor, with screenshots pasted inline (Ctrl+V) and stored next to the task.
//!
//! - **Preview** (the default): the rendered Markdown, its images inline.
//! - **Write**: a Markdown editor. Ctrl+V of an image (or of copied image files, or a drop)
//!   inserts `![capture N](attachments/capture-N.png)` on its own line at the cursor, then
//!   uploads the image off the UI thread; a failed upload removes its line and says why.
//! - **Unsaved changes** are never lost silently: the draft of each task stays in memory while
//!   the user goes elsewhere (another tab, task or screen), the tab shows a dot, and coming back
//!   reopens the draft. Nothing is saved behind the user's back: the agents read the
//!   description at launch, a half-written one must not reach them.
//! - A **closed** task shows its description read-only.
//!
//! The pure logic (names, links, references) lives in `crate::description`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::text::TextView;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Shell, primary};
use crate::client::*;
use crate::components::*;
use crate::description as model;
use crate::i18n::{tr, trf};
use crate::images::Thumb;
use crate::theme::{self, c};
use crate::viewmodel;

actions!(description, [SaveDescription]);

const KEY_CONTEXT: &str = "TaskDescription";

/// Ctrl+S (Cmd+S) saves the description being written.
pub fn key_bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new(
        primary!("s"),
        SaveDescription,
        Some(KEY_CONTEXT),
    )]
}

/// What the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Preview,
    Write,
}

/// A description being written, kept while the user looks elsewhere.
struct Draft {
    /// The saved text the draft started from.
    base: String,
    text: String,
    mode: Mode,
}

/// An image on its way to the service.
struct Upload {
    task: TaskId,
    file: String,
}

/// An image pasted or dropped, before it is read and checked.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// Clipboard bytes and their media type (a Windows screenshot is `image/bmp`).
    Bytes { media_type: String, bytes: Vec<u8> },
    /// A copied or dropped image file, read off the UI thread.
    File(PathBuf),
}

impl Incoming {
    /// The extension of the stored file (a BMP screenshot is stored as PNG); `None` when the
    /// service would refuse it.
    pub fn extension(&self) -> Option<&'static str> {
        match self {
            Self::Bytes { media_type, .. } => {
                model::extension_for(media_type).or(match media_type.as_str() {
                    "image/bmp" | "image/x-bmp" => Some("png"),
                    _ => None,
                })
            }
            Self::File(path) => {
                viewmodel::image_media_type(&path.to_string_lossy()).and_then(model::extension_for)
            }
        }
    }

    /// The image drawn at once, before the service has it (clipboard bytes only).
    pub fn preview_image(&self) -> Option<Arc<Image>> {
        match self {
            Self::Bytes { media_type, bytes } => Some(Arc::new(Image::from_bytes(
                ImageFormat::from_mime_type(media_type).unwrap_or(ImageFormat::Png),
                bytes.clone(),
            ))),
            Self::File(_) => None,
        }
    }

    /// Reads, checks and converts the image. Blocks: call it off the UI thread.
    fn read(self) -> Result<model::ReadyImage, &'static str> {
        let (media_type, bytes) = match self {
            Self::Bytes { media_type, bytes } => (media_type, bytes),
            Self::File(path) => {
                let media_type = viewmodel::image_media_type(&path.to_string_lossy())
                    .ok_or("ui.description.error.type")?;
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if size > model::MAX_ATTACHMENT_BYTES as u64 {
                    return Err("ui.description.error.too_large");
                }
                let bytes = std::fs::read(&path).map_err(|_| "ui.description.error.unreadable")?;
                (media_type.to_owned(), bytes)
            }
        };
        model::prepare_image(&media_type, bytes)
    }
}

/// The images of a clipboard item: copied images, then copied image files. Text gives none
/// (the paste stays a text paste).
pub fn incoming_images(item: &ClipboardItem) -> Vec<Incoming> {
    let mut out = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => out.push(Incoming::Bytes {
                media_type: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            }),
            ClipboardEntry::ExternalPaths(paths) => out.extend(dropped_images(paths)),
            ClipboardEntry::String(_) => {}
        }
    }
    out
}

/// The image files among dropped or copied paths.
pub fn dropped_images(paths: &ExternalPaths) -> Vec<Incoming> {
    paths
        .paths()
        .iter()
        .filter(|p| viewmodel::image_media_type(&p.to_string_lossy()).is_some())
        .map(|p| Incoming::File(p.clone()))
        .collect()
}

/// Uploads one image under `name`, or the next free `capture-<n>` when the name is taken.
/// The stored name, or the i18n key of the reason. Blocks: call it off the UI thread.
pub fn upload(
    client: &dyn ServiceClient,
    project: &ProjectId,
    task: &TaskId,
    name: &str,
    image: Incoming,
) -> Result<String, &'static str> {
    let ready = image.read()?;
    let ext = model::extension_for(&ready.media_type).unwrap_or("png");
    let mut name = name.to_owned();
    for _ in 0..50 {
        match client.upload_task_attachment(
            project,
            task,
            &name,
            &ready.media_type,
            ready.bytes.clone(),
        ) {
            Ok(done) if !done.file.is_empty() => return Ok(done.file),
            Ok(_) => return Ok(name),
            Err(error) if model::is_name_taken(&error) => {
                let n = model::capture_number(&name).unwrap_or(0) + 1;
                name = format!("capture-{n}.{ext}");
            }
            Err(error) => return Err(model::upload_error_key(&error)),
        }
    }
    Err("ui.description.error.exists")
}

/// Asked before deleting an image.
pub struct DeleteImage {
    project: ProjectId,
    task: TaskId,
    file: String,
    referenced: bool,
    busy: bool,
}

pub struct DescriptionState {
    /// The task the panel shows.
    task: Option<TaskId>,
    pub mode: Mode,
    /// The editor holds a draft of `task`.
    editing: bool,
    /// The saved text the draft started from.
    base: String,
    editor: Entity<EditorState>,
    /// Drafts of the other tasks, with unsaved changes.
    drafts: HashMap<TaskId, Draft>,
    uploads: Vec<Upload>,
    /// Pasted images, drawn before the service serves them.
    local: HashMap<(TaskId, String), Arc<Image>>,
    /// Upload failures to tell, newest last.
    failures: Vec<(TaskId, String)>,
    saving: bool,
    /// The text just saved, shown until the service's copy has it.
    just_saved: Option<(TaskId, String)>,
    pub confirm_delete: Option<DeleteImage>,
    /// Tasks the service said are closed.
    closed: HashSet<TaskId>,
    /// Drawn for an image not fetched yet (an empty pixel).
    blank: Arc<Image>,
}

impl DescriptionState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(false)
                .soft_wrap(true)
                .placeholder(tr("ui.description.placeholder"))
        });
        // Typing redraws the unsaved-change marks.
        cx.subscribe_in(
            &editor,
            window,
            |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            task: None,
            mode: Mode::Preview,
            editing: false,
            base: String::new(),
            editor,
            drafts: HashMap::new(),
            uploads: Vec::new(),
            local: HashMap::new(),
            failures: Vec::new(),
            saving: false,
            just_saved: None,
            confirm_delete: None,
            closed: HashSet::new(),
            blank: Arc::new(Image::from_bytes(ImageFormat::Png, blank_png())),
        }
    }

    /// The task has unsaved changes in its description.
    pub fn is_dirty(&self, task: &TaskId, cx: &App) -> bool {
        if self.task.as_ref() == Some(task) {
            return self.editing && model::is_dirty(&self.base, &self.editor.read(cx).value());
        }
        self.drafts
            .get(task)
            .is_some_and(|d| model::is_dirty(&d.base, &d.text))
    }
}

/// The task has unsaved changes in its description (the dot of its tab).
pub fn is_dirty(shell: &Shell, task: &TaskId, cx: &App) -> bool {
    shell.description.is_dirty(task, cx)
}

/// Keeps a pasted image to draw before the service serves it (the new-task form).
pub fn remember(shell: &mut Shell, task: &TaskId, file: &str, image: Arc<Image>) {
    shell
        .description
        .local
        .insert((task.clone(), file.to_owned()), image);
}

/// A transparent 1x1 PNG.
fn blank_png() -> Vec<u8> {
    let mut png = Vec::new();
    let _ = image::RgbaImage::new(1, 1)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png);
    png
}

fn is_closed(shell: &Shell, task: &TaskId) -> bool {
    shell.description.closed.contains(task)
        || shell
            .store
            .client
            .closed_tasks()
            .is_ok_and(|closed| closed.iter().any(|t| &t.id == task))
}

/// The saved description of the selected task; `None` while it loads.
fn saved_text(shell: &Shell, task: &TaskId) -> Option<String> {
    let info = shell
        .cockpit
        .life
        .info
        .as_ref()
        .filter(|_| shell.cockpit.selected.as_ref() == Some(task));
    if let Some((saved_task, text)) = &shell.description.just_saved
        && saved_task == task
        && info.is_none_or(|i| i.description != *text)
    {
        return Some(text.clone());
    }
    info.map(|i| i.description.clone())
}

/// Points the panel at `task`: the draft of the previous task is kept if it has changes, the
/// draft of `task` comes back if it had one.
fn sync(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.description;
    if st.task.as_ref() == Some(task) {
        return;
    }
    if let Some(previous) = st.task.take()
        && st.editing
    {
        let text = st.editor.read(cx).value().to_string();
        if model::is_dirty(&st.base, &text) {
            st.drafts.insert(
                previous,
                Draft {
                    base: std::mem::take(&mut st.base),
                    text,
                    mode: st.mode,
                },
            );
        }
    }
    st.task = Some(task.clone());
    st.confirm_delete = None;
    match st.drafts.remove(task) {
        Some(draft) => {
            st.editing = true;
            st.mode = draft.mode;
            st.base = draft.base;
            st.editor
                .update(cx, |e, cx| e.set_value(draft.text, window, cx));
        }
        None => {
            st.editing = false;
            st.mode = Mode::Preview;
            st.base.clear();
        }
    }
}

/// Opens the editor on the saved text (or keeps the draft already open).
fn start_writing(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    if !shell.description.editing {
        let saved = saved_text(shell, task).unwrap_or_default();
        let st = &mut shell.description;
        st.editing = true;
        st.base = saved.clone();
        st.editor.update(cx, |e, cx| e.set_value(saved, window, cx));
    }
    shell.description.mode = Mode::Write;
    let editor = shell.description.editor.clone();
    editor.update(cx, |e, cx| e.focus(window, cx));
    cx.notify();
}

/// Drops the draft and shows the saved text.
fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.description;
    st.editing = false;
    st.mode = Mode::Preview;
    let base = std::mem::take(&mut st.base);
    st.editor.update(cx, |e, cx| e.set_value(base, window, cx));
    cx.notify();
}

/// Runs `job` off the UI thread, then `done` on it with the result (errors included).
pub(crate) fn spawn<T: Send + 'static>(
    shell: &Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = shell.store.client.clone();
    let running = cx
        .background_executor()
        .spawn(async move { job(client.as_ref()) });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            done(shell, result, window, cx);
            shell.reload_live(window, cx);
        });
    })
    .detach();
}

/// Saves the draft of the selected task (Ctrl+S or the save button).
fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.description;
    let Some(task) = st.task.clone() else {
        return;
    };
    if !st.editing || st.saving {
        return;
    }
    let Some(project) = shell.store.task(&task).map(|t| t.project.clone()) else {
        return;
    };
    let text = st.editor.read(cx).value().to_string();
    shell.description.saving = true;
    cx.notify();
    let sent = text.clone();
    spawn(
        shell,
        window,
        cx,
        move |client| client.set_task_description(&project, &task, &sent),
        move |shell, result, _, cx| {
            let st = &mut shell.description;
            st.saving = false;
            match result {
                Ok(()) => {
                    if st
                        .task
                        .as_ref()
                        .is_some_and(|t| shell.cockpit.selected.as_ref() == Some(t))
                    {
                        let current = st.editor.read(cx).value().to_string();
                        // Typed while saving: the draft stays open on the newer text.
                        if current == text {
                            st.editing = false;
                            st.mode = Mode::Preview;
                        }
                        st.base = text.clone();
                    }
                    st.just_saved = st.task.clone().map(|t| (t, text));
                }
                Err(ClientError::Api { code, .. }) if code == "task_closed" => {
                    if let Some(task) = st.task.clone() {
                        st.closed.insert(task);
                    }
                    shell.store.error = Some(tr("ui.description.read_only").to_string());
                }
                Err(error) => shell.store.error = Some(error.to_string()),
            }
            cx.notify();
        },
    );
}

/// Inserts the links of pasted or dropped images at the cursor, then uploads them.
pub fn paste(
    shell: &mut Shell,
    images: Vec<Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.description.task.clone() else {
        return;
    };
    let Some(project) = shell.store.task(&task).map(|t| t.project.clone()) else {
        return;
    };
    if is_closed(shell, &task) {
        return;
    }
    if !shell.description.editing || shell.description.mode != Mode::Write {
        start_writing(shell, &task, window, cx);
    }
    let listed: Vec<String> = shell
        .store
        .client
        .task_attachments(&project, &task)
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.file)
        .collect();
    for image in images {
        let Some(ext) = image.extension() else {
            shell.description.failures.push((
                task.clone(),
                trf(
                    "ui.description.upload_failed",
                    &[
                        ("file", String::from("?")),
                        ("reason", tr("ui.description.error.type").to_string()),
                    ],
                )
                .to_string(),
            ));
            continue;
        };
        let st = &mut shell.description;
        let text = st.editor.read(cx).value().to_string();
        let referenced = model::referenced_files(&text);
        let taken = listed
            .iter()
            .map(String::as_str)
            .chain(referenced.iter().map(String::as_str))
            .chain(st.uploads.iter().map(|u| u.file.as_str()))
            .chain(
                st.local
                    .keys()
                    .filter(|(t, _)| t == &task)
                    .map(|(_, f)| f.as_str()),
            );
        let name = model::next_capture_name(taken, ext);
        let cursor = st.editor.read(cx).cursor();
        let insert = model::line_insertion(&text, cursor, &model::image_link(&name));
        st.editor.update(cx, |e, cx| e.insert(insert, window, cx));
        if let Some(preview) = image.preview_image() {
            st.local.insert((task.clone(), name.clone()), preview);
        }
        st.uploads.push(Upload {
            task: task.clone(),
            file: name.clone(),
        });
        let (p, t, n) = (project.clone(), task.clone(), name.clone());
        spawn(
            shell,
            window,
            cx,
            move |client| upload(client, &p, &t, &n, image),
            move |shell, result, window, cx| finish_upload(shell, &name, result, window, cx),
        );
    }
    cx.notify();
}

/// An upload ended: the link follows a renamed file, or goes away with a failed one.
fn finish_upload(
    shell: &mut Shell,
    name: &str,
    result: Result<String, &'static str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.description;
    let Some(ix) = st.uploads.iter().position(|u| u.file == name) else {
        return;
    };
    let upload = st.uploads.remove(ix);
    let task = upload.task;
    let edit = |st: &mut DescriptionState,
                window: &mut Window,
                cx: &mut Context<Shell>,
                change: &dyn Fn(&str) -> String| {
        if st.task.as_ref() == Some(&task) && st.editing {
            let text = st.editor.read(cx).value().to_string();
            let changed = change(&text);
            if changed != text {
                st.editor
                    .update(cx, |e, cx| e.replace_all(changed, window, cx));
            }
        } else if let Some(draft) = st.drafts.get_mut(&task) {
            draft.text = change(&draft.text);
        }
    };
    match result {
        Ok(stored) if stored == name => {}
        Ok(stored) => {
            edit(st, window, cx, &|text| {
                model::rename_link(text, name, &stored)
            });
            if let Some(image) = st.local.remove(&(task.clone(), name.to_owned())) {
                st.local.insert((task.clone(), stored), image);
            }
        }
        Err(key) => {
            edit(st, window, cx, &|text| model::remove_link_lines(text, name));
            st.local.remove(&(task.clone(), name.to_owned()));
            if key == "ui.description.error.closed" {
                st.closed.insert(task.clone());
            }
            st.failures.push((
                task.clone(),
                trf(
                    "ui.description.upload_failed",
                    &[("file", name.to_owned()), ("reason", tr(key).to_string())],
                )
                .to_string(),
            ));
        }
    }
    cx.notify();
}

fn delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.description.confirm_delete.as_mut() else {
        return;
    };
    if dialog.busy {
        return;
    }
    dialog.busy = true;
    let (project, task, file) = (
        dialog.project.clone(),
        dialog.task.clone(),
        dialog.file.clone(),
    );
    spawn(
        shell,
        window,
        cx,
        {
            let (project, task, file) = (project.clone(), task.clone(), file.clone());
            move |client| client.delete_task_attachment(&project, &task, &file)
        },
        move |shell, result, _, cx| {
            match result {
                Ok(()) => {
                    shell.description.confirm_delete = None;
                    shell
                        .description
                        .local
                        .remove(&(task.clone(), file.clone()));
                    shell
                        .store
                        .thumbs
                        .forget(&AttachmentSource::Task(project, task), &file);
                }
                Err(error) => {
                    shell.description.confirm_delete = None;
                    shell.store.error = Some(error.to_string());
                }
            }
            cx.notify();
        },
    );
}

/// Esc closes the delete confirmation (unless it works).
pub fn close_dialog(shell: &mut Shell) -> bool {
    if shell
        .description
        .confirm_delete
        .as_ref()
        .is_some_and(|d| !d.busy)
    {
        shell.description.confirm_delete = None;
        return true;
    }
    false
}

// ---------------------------------------------------------------- render

/// The image to draw for a task file: the pasted bytes first, else the fetched copy.
fn image_of(shell: &Shell, project: &ProjectId, task: &TaskId, file: &str) -> Thumb {
    if let Some(image) = shell
        .description
        .local
        .get(&(task.clone(), file.to_owned()))
    {
        return Thumb::Ready(Arc::clone(image));
    }
    let media_type = viewmodel::image_media_type(file).unwrap_or("image/png");
    shell.store.thumbs.get(
        &AttachmentSource::Task(project.clone(), task.clone()),
        file,
        media_type,
    )
}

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
    bar = bar.child(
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
            ),
    );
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
fn preview(shell: &Shell, project: &ProjectId, task: &TaskId, text: &str) -> AnyElement {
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
    TextView::markdown("description-preview", text.to_owned())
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

/// One image of the strip: its thumbnail, an "unlinked" mark, and its delete button.
#[allow(clippy::too_many_arguments)]
fn tile(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    file: &str,
    referenced: bool,
    writing: bool,
    read_only: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let thumb = image_of(shell, project, task, file);
    let label = if writing {
        trf("ui.description.insert", &[("file", file.to_owned())])
    } else {
        trf("ui.description.open", &[("file", file.to_owned())])
    };
    let mut lines = vec![label.clone()];
    if !referenced {
        lines.push(tr("ui.description.not_referenced_hint"));
    }
    let large = match &thumb {
        Thumb::Ready(image) => Some(Arc::clone(image)),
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
                let editor = this.description.editor.clone();
                let text = editor.read(cx).value().to_string();
                let cursor = editor.read(cx).cursor();
                let insert = model::line_insertion(&text, cursor, &link);
                editor.update(cx, |e, cx| {
                    e.insert(insert, window, cx);
                    e.focus(window, cx);
                });
            } else if let Some(image) = large.clone() {
                this.lightbox = Some(image);
            }
            cx.notify();
        }))
        .child(match thumb {
            Thumb::Ready(image) => img(image)
                .size_full()
                .object_fit(ObjectFit::Cover)
                .into_any_element(),
            Thumb::Loading => div().into_any_element(),
            Thumb::Failed => {
                icon_colored(AppIcon::ImageMissing, ICON, theme::TEXT_SUBTLE).into_any_element()
            }
        });
    let picture = with_tooltip_lines(focusable(picture), lines);
    let mut caption = div()
        .flex()
        .items_center()
        .gap_1()
        .w(px(72.))
        .min_w_0()
        .text_size(px(theme::TEXT_META - 1.))
        .text_color(c(theme::TEXT_SUBTLE));
    if referenced {
        caption = caption.child(div().truncate().child(file.to_owned()));
    } else {
        caption = caption
            .child(icon(AppIcon::Unlinked, 12.))
            .child(div().truncate().child(tr("ui.description.not_referenced")));
    }
    let mut framed = div().relative().child(picture);
    if !read_only {
        let (project, task, file) = (project.clone(), task.clone(), file.to_owned());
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
                    let text = if this.description.editing {
                        this.description.editor.read(cx).value().to_string()
                    } else {
                        saved_text(this, &task).unwrap_or_default()
                    };
                    this.description.confirm_delete = Some(DeleteImage {
                        project: project.clone(),
                        task: task.clone(),
                        referenced: model::is_referenced(&text, &file),
                        file: file.clone(),
                        busy: false,
                    });
                    cx.notify();
                })),
            ),
        );
    }
    div().flex().flex_col().gap_1().child(framed).child(caption)
}

/// The images of the task, with the uploads in progress and the failures.
fn strip(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
    text: &str,
    read_only: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let st = &shell.description;
    let listed = shell
        .store
        .client
        .task_attachments(project, task)
        .unwrap_or_default();
    let uploading: Vec<&Upload> = st.uploads.iter().filter(|u| &u.task == task).collect();
    let failures: Vec<&String> = st
        .failures
        .iter()
        .filter(|(t, _)| t == task)
        .map(|(_, m)| m)
        .collect();
    if listed.is_empty() && uploading.is_empty() && failures.is_empty() {
        return None;
    }
    let writing = st.editing && st.mode == Mode::Write;
    let mut column = div().flex().flex_col().gap_2().flex_none();
    for upload in &uploading {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::ImageUpload, ICON_SMALL))
                .child(trf(
                    "ui.description.uploading",
                    &[("file", upload.file.clone())],
                )),
        );
    }
    if !failures.is_empty() {
        let mut box_ = div()
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .text_size(px(theme::TEXT_SECONDARY));
        let mut lines = div().flex().flex_col().flex_1().min_w_0().gap_0p5();
        for failure in failures {
            lines = lines.child(failure.clone());
        }
        let dismiss_task = task.clone();
        box_ = box_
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
                    this.description
                        .failures
                        .retain(|(t, _)| t != &dismiss_task);
                    cx.notify();
                })),
            );
        column = column.child(box_);
    }
    if !listed.is_empty() {
        let mut tiles = div().flex().flex_wrap().gap_3().pt_1p5();
        for attachment in &listed {
            let referenced = model::is_referenced(text, &attachment.file);
            tiles = tiles.child(tile(
                shell,
                project,
                task,
                &attachment.file,
                referenced,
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

/// The Description panel of a task. `embedded`: inside the sheet of a task never started
/// (the sheet scrolls); otherwise it fills the tab and scrolls itself.
pub fn panel(
    shell: &mut Shell,
    card: &TaskCard,
    embedded: bool,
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
                    let images = incoming_images(item);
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
            let editor = if embedded {
                editor.h(px(340.))
            } else {
                editor.h(relative(1.))
            };
            div()
                .flex_1()
                .min_h(px(96.))
                .flex()
                .flex_col()
                .child(editor)
                .into_any_element()
        }
        (_, None) => muted(tr("ui.catalog.loading")).into_any_element(),
        (_, Some(text)) if text.trim().is_empty() => empty(&task, read_only, cx).into_any_element(),
        (_, Some(text)) => preview(shell, &project, &task, text),
    };
    let writing = st.mode == Mode::Write && st.editing;
    let text_for_refs = shown.clone().unwrap_or_default();
    let strip = strip(shell, &project, &task, &text_for_refs, read_only, cx);
    let toolbar = toolbar(shell, &task, read_only, dirty, cx);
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
                let images = dropped_images(paths);
                if !images.is_empty() {
                    paste(this, images, window, cx);
                }
            }));
    }
    if embedded {
        // The sheet scrolls: everything follows on.
        root = root.child(toolbar).child(body).children(strip);
    } else if writing {
        // The editor takes the height; the images stay in a short band under it.
        root = root
            .flex_1()
            .px_4()
            .pb_3()
            .child(toolbar)
            .child(div().flex_1().min_h(px(96.)).flex().flex_col().child(body))
            .children(strip.map(|s| {
                div()
                    .id("description-strip")
                    .flex_none()
                    .max_h(px(124.))
                    .overflow_y_scroll()
                    .child(s)
            }));
    } else {
        // Read as a page: the text then its images, in one scroll, at a readable width.
        root = root.flex_1().child(div().px_4().child(toolbar)).child(
            div()
                .id("description-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_6()
                .pb_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_5()
                        .w_full()
                        .max_w(px(760.))
                        .child(body)
                        .children(strip),
                ),
        );
    }
    root.into_any_element()
}

/// "Delete this image?" over the window.
pub fn delete_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.description.confirm_delete.as_ref()?;
    let busy = dialog.busy;
    let close = if busy {
        dialog_close("description-delete-x", false)
    } else {
        dialog_close("description-delete-x", true).on_click(cx.listener(|this, _, _, cx| {
            this.description.confirm_delete = None;
            cx.notify();
        }))
    };
    let mut panel = modal_panel(460.)
        .child(dialog_title(
            trf(
                "ui.description.delete_title",
                &[("file", dialog.file.clone())],
            ),
            close,
        ))
        .child(div().child(tr("ui.description.delete_body")));
    if dialog.referenced {
        panel = panel.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_MUTED))
                .text_size(px(theme::TEXT_SECONDARY))
                .child(icon(AppIcon::Info, ICON))
                .child(div().flex_1().child(tr("ui.description.delete_referenced"))),
        );
    }
    let confirm = button_with_icon(
        "description-delete-go",
        AppIcon::Trash,
        tr("ui.description.delete_confirm"),
        BtnKind::Danger,
    );
    let confirm = if busy {
        disabled(confirm)
    } else {
        confirm.on_click(cx.listener(|this, _, window, cx| delete(this, window, cx)))
    };
    panel = panel.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(
                    "description-delete-cancel",
                    tr("ui.description.cancel"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.description.confirm_delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    Some(modal("description-delete", panel))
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
