//! What is typed on the project pages: the text areas, what changed, taking a file.

use gpui_kit::component::input::{EditorState, TextareaState};
use gpui_kit::*;
use honeypot_core::ProjectId;

use super::{Create, Detail};
use crate::app::Shell;
use crate::screens::project_form::ProjectForm;
use honeypot_client::config::ProjectConfigFile;
use honeypot_ui::i18n::tr;
use honeypot_ui::view_switch::{self, ViewMode};

fn prompt_area(window: &mut Window, cx: &mut Context<Shell>) -> Entity<TextareaState> {
    let area = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(6, 24)
            .placeholder(tr("ui.project.prompt_placeholder"))
    });
    cx.subscribe_in(
        &area,
        window,
        |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
            if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                cx.notify();
            }
        },
    )
    .detach();
    area
}

fn yaml_area(window: &mut Window, cx: &mut Context<Shell>) -> Entity<EditorState> {
    let editor = view_switch::yaml_editor(window, cx);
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
    editor
}

impl Detail {
    pub(super) fn new(id: ProjectId, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            id,
            file: None,
            mode: ViewMode::Form,
            form: ProjectForm::new(window, cx),
            yaml: yaml_area(window, cx),
            yaml_error: None,
            yaml_generated: false,
            diagnostics: Vec::new(),
            warnings: Vec::new(),
            conflict: None,
            saving: false,
            saved_at: None,
            error: None,
            prompt: prompt_area(window, cx),
            prompt_saving: false,
            prompt_saved_at: None,
            prompt_conflict: None,
            prompt_error: None,
            repos: Vec::new(),
            agents: Vec::new(),
        }
    }

    /// The configuration differs from the file.
    pub(super) fn config_dirty(&self, cx: &App) -> bool {
        let Some(file) = &self.file else {
            return false;
        };
        match self.mode {
            ViewMode::Form => self.form.draft(cx).as_ref() != Some(&file.config),
            ViewMode::Yaml => self.yaml.read(cx).value().as_ref() != file.text,
        }
    }

    pub(super) fn prompt_dirty(&self, cx: &App) -> bool {
        self.file
            .as_ref()
            .is_some_and(|f| self.prompt.read(cx).value().as_ref() != f.prompt.text)
    }

    /// Puts the file in the fields (after a read, a save or a reload).
    pub(super) fn take_config(
        &mut self,
        file: &ProjectConfigFile,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.form.fill(&file.config, window, cx);
        let text = file.text.clone();
        self.yaml.update(cx, |s, cx| s.set_value(text, window, cx));
        self.yaml_generated = false;
        self.yaml_error = None;
        self.diagnostics.clear();
        view_switch::show_diagnostics(&self.yaml, &[], cx);
        self.conflict = None;
    }

    pub(super) fn take_prompt(
        &mut self,
        file: &ProjectConfigFile,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let text = file.prompt.text.clone();
        self.prompt
            .update(cx, |s, cx| s.set_value(text, window, cx));
        self.prompt_conflict = None;
    }
}

impl Create {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            group: None,
            form: ProjectForm::blank(window, cx),
            prompt: prompt_area(window, cx),
            diagnostics: Vec::new(),
            id_error: None,
            error: None,
            saving: false,
        }
    }

    pub(super) fn touched(&self, cx: &App) -> bool {
        self.form.touched(cx) || !self.prompt.read(cx).value().trim().is_empty()
    }
}
