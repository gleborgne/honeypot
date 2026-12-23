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
//! The pure logic (names, links, references) lives in `honeypot_client::description`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::component::input::EditorState;
use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::{Shell, primary};
use honeypot_client::description as model;
use honeypot_ui::i18n::tr;

mod deletion;
mod editing;
mod files;
mod incoming;
mod panel;
mod uploads;

pub use deletion::{close_dialog, delete_dialog};
pub(crate) use editing::spawn;
pub use files::{chips, failures_box, file_chip, first_image};
pub use incoming::{Incoming, incoming, pick_files, take_drop};
pub use panel::{demo_write, panel, unsaved_dot};
pub use uploads::{attach, fail, upload};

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
