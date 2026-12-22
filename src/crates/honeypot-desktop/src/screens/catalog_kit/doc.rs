//! The file open in an editor, and the client call that always ends its "saving…" state.

use gpui_kit::component::input::{EditorState, InputEvent, Position};
use gpui_kit::*;
use honeypot_core::ProjectId;

use super::problems::Problem;
use crate::app::Shell;
use honeypot_client::config::{ConfigScope, TaskUse, UsedBy};
use honeypot_ui::view_switch::ViewMode;
use honeypot_ui::view_switch::yaml_editor;

// ---------------------------------------------------------------- the open file

/// The file open in an editor: what was read, the YAML view's text, and the save state. The
/// screen adds its form next to it.
pub struct Doc {
    pub name: String,
    /// Project the file lives in (`None`: the root folder). Saves and deletes go there.
    pub location: Option<ProjectId>,
    pub scope: ConfigScope,
    pub path: std::path::PathBuf,
    pub hash: String,
    /// The text as read: the YAML view is "changed" when it differs.
    pub base_text: String,
    pub yaml: Entity<EditorState>,
    pub view: ViewMode,
    pub used_by: Vec<UsedBy>,
    /// The open tasks that run the file (orchestrations).
    pub tasks: Vec<TaskUse>,
    pub problems: Vec<Problem>,
    /// The file changed since it was read (`Some(None)`: it is gone).
    pub conflict: Option<Option<String>>,
    pub saving: bool,
    /// Shown next to Save until the next edit.
    pub saved: bool,
    /// Bumped by every edit of the YAML view: a late check of an older text is dropped.
    pub generation: u64,
}

pub struct DocSource {
    pub name: String,
    pub location: Option<ProjectId>,
    pub scope: ConfigScope,
    pub path: std::path::PathBuf,
    pub hash: String,
    pub text: String,
    pub used_by: Vec<UsedBy>,
    pub tasks: Vec<TaskUse>,
}

impl Doc {
    /// `on_change` runs after each edit of the YAML view.
    pub fn new(
        source: DocSource,
        on_change: fn(&mut Shell, &mut Window, &mut Context<Shell>),
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let text = source.text.clone();
        let yaml = yaml_editor(window, cx);
        yaml.update(cx, |state, cx| state.set_value(text, window, cx));
        cx.subscribe_in(
            &yaml,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    on_change(shell, window, cx);
                }
            },
        )
        .detach();
        Self {
            name: source.name,
            location: source.location,
            scope: source.scope,
            path: source.path,
            hash: source.hash,
            base_text: source.text,
            yaml,
            view: ViewMode::Form,
            used_by: source.used_by,
            tasks: source.tasks,
            problems: Vec::new(),
            conflict: None,
            saving: false,
            saved: false,
            generation: 0,
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.yaml.read(cx).value().to_string()
    }

    /// Replaces the YAML view's text (no change event).
    pub fn set_text(&self, text: String, window: &mut Window, cx: &mut App) {
        self.yaml
            .update(cx, |state, cx| state.set_value(text, window, cx));
    }

    /// The file as read again (after a save, or "reload"): it becomes the new base.
    pub fn reset(&mut self, source: DocSource, window: &mut Window, cx: &mut App) {
        self.set_text(source.text.clone(), window, cx);
        self.hash = source.hash;
        self.base_text = source.text;
        self.used_by = source.used_by;
        self.tasks = source.tasks;
        self.path = source.path;
        self.scope = source.scope;
        self.location = source.location;
        self.problems.clear();
        self.conflict = None;
        self.saving = false;
        self.generation += 1;
    }

    /// Moves the YAML view's cursor to a 1-based line and column, and shows that view.
    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut App) {
        self.view = ViewMode::Yaml;
        let position = Position::new(line.saturating_sub(1), column.saturating_sub(1));
        self.yaml.update(cx, |state, cx| {
            state.set_cursor_position(position, window, cx)
        });
    }
}

/// Runs a client call off the UI thread; `done` also gets the failures (as `None`, the error
/// already in the banner), so a "saving…" state always ends.
pub fn call_soft<T: Send + 'static>(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn honeypot_client::ServiceClient) -> honeypot_client::ClientResult<T>
    + Send
    + 'static,
    done: impl FnOnce(&mut Shell, Option<T>, &mut Window, &mut Context<Shell>) + 'static,
) {
    shell.call(
        window,
        cx,
        move |client| Ok(job(client)),
        move |shell, result, window, cx| {
            let value = shell.store.acted(result);
            done(shell, value, window, cx);
        },
    );
}
