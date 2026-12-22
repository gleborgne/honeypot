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

/// A file pasted, dropped or picked, before it is read and checked.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// The bytes of a copied image and their media type (a Windows screenshot is `image/bmp`).
    Bytes { media_type: String, bytes: Vec<u8> },
    /// A file of the disk, of any type, read off the UI thread.
    File(PathBuf),
}

/// What receives files: the form of a new task, a task being prepared.
pub type Receive = fn(&mut Shell, Vec<Incoming>, &mut Window, &mut Context<Shell>);

impl Incoming {
    /// The name to store it under, free among `taken`: `capture-<n>` for a copied image (a BMP
    /// is stored as PNG), else the name of the file. `None` for an image format the service
    /// would refuse.
    pub fn name(&self, taken: &[String]) -> Option<String> {
        match self {
            Self::Bytes { media_type, .. } => {
                let ext = model::extension_for(media_type).or(match media_type.as_str() {
                    "image/bmp" | "image/x-bmp" => Some("png"),
                    _ => None,
                })?;
                Some(model::next_capture_name(
                    taken.iter().map(String::as_str),
                    ext,
                ))
            }
            Self::File(path) => {
                let name = path.file_name()?.to_string_lossy();
                Some(model::free_name(&model::stored_name(&name), taken))
            }
        }
    }

    pub fn is_image(&self) -> bool {
        match self {
            Self::Bytes { .. } => true,
            Self::File(path) => viewmodel::image_media_type(&path.to_string_lossy()).is_some(),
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

    /// Reads and checks the file, converts an image. Blocks: call it off the UI thread.
    pub fn read(self) -> Result<model::ReadyFile, &'static str> {
        let (media_type, bytes) = match self {
            Self::Bytes { media_type, bytes } => (media_type, bytes),
            Self::File(path) => {
                let image = viewmodel::image_media_type(&path.to_string_lossy());
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if size > model::MAX_ATTACHMENT_BYTES as u64 {
                    return Err("ui.description.error.too_large");
                }
                let bytes = std::fs::read(&path).map_err(|_| "ui.description.error.unreadable")?;
                let Some(media_type) = image else {
                    return Ok(model::ReadyFile {
                        media_type: "application/octet-stream".into(),
                        bytes,
                    });
                };
                (media_type.to_owned(), bytes)
            }
        };
        model::prepare_image(&media_type, bytes)
    }
}

/// The files of a clipboard item: copied images, then copied files. Text gives none (the paste
/// stays a text paste).
pub fn incoming(item: &ClipboardItem) -> Vec<Incoming> {
    let mut out = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => out.push(Incoming::Bytes {
                media_type: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            }),
            ClipboardEntry::ExternalPaths(paths) => out.extend(dropped(paths)),
            ClipboardEntry::String(_) => {}
        }
    }
    out
}

/// The files among dropped or copied paths; folders are left out.
pub fn dropped(paths: &ExternalPaths) -> Vec<Incoming> {
    paths
        .paths()
        .iter()
        .filter(|p| !p.is_dir())
        .map(|p| Incoming::File(p.clone()))
        .collect()
}

/// Opens the system file picker and hands over the chosen files.
pub fn pick_files(receive: Receive, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(tr("ui.files.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let files = paths.into_iter().map(Incoming::File).collect();
        let _ = this.update_in(cx, |shell, window, cx| receive(shell, files, window, cx));
    })
    .detach();
}

/// Uploads one file under `name`, or the next free name when it is taken meanwhile.
/// The stored name, or the i18n key of the reason. Blocks: call it off the UI thread.
pub fn upload(
    client: &dyn ServiceClient,
    project: &ProjectId,
    task: &TaskId,
    name: &str,
    file: Incoming,
) -> Result<String, &'static str> {
    let ready = file.read()?;
    let wanted = name;
    let mut name = name.to_owned();
    let mut taken = Vec::new();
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
                taken.push(name);
                name = match (model::capture_number(wanted), wanted.rsplit_once('.')) {
                    (Some(_), Some((_, ext))) => {
                        model::next_capture_name(taken.iter().map(String::as_str), ext)
                    }
                    _ => model::free_name(wanted, &taken),
                };
            }
            Err(error) => return Err(model::upload_error_key(&error)),
        }
    }
    Err("ui.description.error.exists")
}

/// Asked before deleting a file.
pub struct DeleteFile {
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
    pub confirm_delete: Option<DeleteFile>,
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

/// Files pasted or dropped on the description: the images get their link at the cursor, the
/// other files are attached to the task.
pub fn paste(
    shell: &mut Shell,
    files: Vec<Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.description.task.clone() else {
        return;
    };
    let (images, others): (Vec<_>, Vec<_>) = files.into_iter().partition(Incoming::is_image);
    if !images.is_empty() && !is_closed(shell, &task) {
        if !shell.description.editing || shell.description.mode != Mode::Write {
            start_writing(shell, &task, window, cx);
        }
        attach(shell, &task, images, true, window, cx);
    }
    attach(shell, &task, others, false, window, cx);
}

/// Adds files to a task and uploads them. `link`: an image link goes in the text at the cursor.
pub fn attach(
    shell: &mut Shell,
    task: &TaskId,
    files: Vec<Incoming>,
    link: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let task = task.clone();
    let Some(project) = shell.store.task(&task).map(|t| t.project.clone()) else {
        return;
    };
    if is_closed(shell, &task) {
        return;
    }
    let listed: Vec<String> = shell
        .store
        .client
        .task_attachments(&project, &task)
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.file)
        .collect();
    for image in files {
        let st = &mut shell.description;
        let text = if st.editing && st.task.as_ref() == Some(&task) {
            st.editor.read(cx).value().to_string()
        } else {
            String::new()
        };
        let taken: Vec<String> = listed
            .iter()
            .cloned()
            .chain(model::referenced_files(&text))
            .chain(
                st.uploads
                    .iter()
                    .filter(|u| u.task == task)
                    .map(|u| u.file.clone()),
            )
            .chain(
                st.local
                    .keys()
                    .filter(|(t, _)| t == &task)
                    .map(|(_, f)| f.clone()),
            )
            .collect();
        let Some(name) = image.name(&taken) else {
            fail(shell, &task, "?", "ui.description.error.type");
            continue;
        };
        if link {
            let cursor = st.editor.read(cx).cursor();
            let insert = model::line_insertion(&text, cursor, &model::image_link(&name));
            st.editor.update(cx, |e, cx| e.insert(insert, window, cx));
        }
        if let Some(preview) = image.preview_image() {
            st.local.insert((task.clone(), name.clone()), preview);
        }
        st.uploads.push(Upload {
            task: task.clone(),
            file: name.clone(),
        });
        let (p, t, n) = (project.clone(), task.clone(), name.clone());
        let of = task.clone();
        spawn(
            shell,
            window,
            cx,
            move |client| upload(client, &p, &t, &n, image),
            move |shell, result, window, cx| finish_upload(shell, &of, &name, result, window, cx),
        );
    }
    cx.notify();
}

/// Keeps the reason a file did not reach the task, told next to its files.
pub fn fail(shell: &mut Shell, task: &TaskId, file: &str, reason: &str) {
    let text = trf(
        "ui.description.upload_failed",
        &[
            ("file", file.to_owned()),
            ("reason", tr(reason).to_string()),
        ],
    );
    shell
        .description
        .failures
        .push((task.clone(), text.to_string()));
}

/// An upload ended: the link follows a renamed file, or goes away with a failed one.
fn finish_upload(
    shell: &mut Shell,
    of: &TaskId,
    name: &str,
    result: Result<String, &'static str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.description;
    let Some(ix) = st
        .uploads
        .iter()
        .position(|u| u.file == name && &u.task == of)
    else {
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
            fail(shell, &task, name, key);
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
        .text_size(px(theme::TEXT_META - 1.))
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

/// Asks before deleting a file of the task; says so when its text shows the file.
pub fn ask_delete(shell: &mut Shell, task: &TaskId, file: &str, cx: &mut Context<Shell>) {
    let Some(project) = shell.store.task(task).map(|t| t.project.clone()) else {
        return;
    };
    let st = &shell.description;
    let text = if st.editing && st.task.as_ref() == Some(task) {
        st.editor.read(cx).value().to_string()
    } else {
        saved_text(shell, task).unwrap_or_default()
    };
    shell.description.confirm_delete = Some(DeleteFile {
        project,
        task: task.clone(),
        referenced: model::is_referenced(&text, file),
        file: file.to_owned(),
        busy: false,
    });
    cx.notify();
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
            .text_size(px(theme::TEXT_SECONDARY))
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
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_SECONDARY));
    let chip = match image {
        Some(image) => chip.py(px(5.)).pl(px(6.)).child(
            div()
                .w(px(78.))
                .h(px(50.))
                .flex_none()
                .overflow_hidden()
                .rounded(px(5.))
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
pub fn chips(shell: &Shell, card: &TaskCard, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let (project, task) = (&card.project, &card.id);
    let listed = shell
        .store
        .client
        .task_attachments(project, task)
        .unwrap_or_default();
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
            chip = chip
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

/// The files of the task, with the uploads in progress and the failures.
fn strip(
    shell: &Shell,
    project: &ProjectId,
    task: &TaskId,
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
    let failures = failures_box(shell, task, cx);
    if listed.is_empty() && uploading.is_empty() && failures.is_none() {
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
    let strip = strip(shell, &project, &task, read_only, cx);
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
                let images = dropped(paths);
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
