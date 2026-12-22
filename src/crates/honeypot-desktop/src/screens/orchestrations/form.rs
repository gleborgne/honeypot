//! The step editor's state: the steps as typed, their checks, and the actions that add, move and remove them.

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;
use honeypot_config::model::{ActionKind, GateKind, Orchestration, Step};

use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::catalog_draft::{self as draft, ErrorChoice, StepDraft, StepType};

/// The step editor. `base` is the orchestration it was filled from: inputs, outputs,
/// overrides and the inner steps of loops travel in it untouched.
pub(super) struct OrchForm {
    pub(super) base: Orchestration,
    pub(super) description: Entity<TextareaState>,
    pub(super) steps: Vec<StepRow>,
    pub(super) selected: Option<usize>,
}

/// One step as the editor shows it: choices as values, text fields as inputs.
pub(super) struct StepRow {
    pub(super) kind: StepType,
    pub(super) gate: GateKind,
    pub(super) action: ActionKind,
    pub(super) on_error: ErrorChoice,
    pub(super) on_reject: Option<String>,
    pub(super) rollback: bool,
    pub(super) target: String,
    pub(super) allowed: Vec<String>,
    pub(super) id: Entity<InputState>,
    pub(super) input: Entity<InputState>,
    pub(super) output: Entity<InputState>,
    pub(super) number: Entity<InputState>,
    pub(super) command: Entity<InputState>,
    pub(super) repo: Entity<InputState>,
    pub(super) on_error_value: Entity<InputState>,
    pub(super) original: Option<Step>,
}

impl StepRow {
    pub(super) fn new(d: StepDraft, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut input =
            |value: &str, placeholder: &'static str| text_input(value, tr(placeholder), window, cx);
        Self {
            id: input(&d.id, "ui.catalog.step.id_placeholder"),
            input: input(&d.input, "ui.catalog.step.files_placeholder"),
            output: input(&d.output, "ui.catalog.step.files_placeholder"),
            number: input(&d.number, "ui.catalog.step.number_placeholder"),
            command: input(&d.command, "ui.catalog.step.command_placeholder"),
            repo: input(&d.repo, "ui.catalog.step.repo_placeholder"),
            on_error_value: input(&d.on_error_value, "ui.catalog.step.on_error_placeholder"),
            kind: d.kind,
            gate: d.gate,
            action: d.action,
            on_error: d.on_error,
            on_reject: d.on_reject,
            rollback: d.rollback,
            target: d.target,
            allowed: d.allowed,
            original: d.original,
        }
    }

    pub(super) fn id_value(&self, cx: &App) -> String {
        self.id.read(cx).value().trim().to_owned()
    }

    pub(super) fn draft(&self, cx: &App) -> StepDraft {
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        StepDraft {
            kind: self.kind,
            id: value(&self.id),
            target: self.target.clone(),
            allowed: self.allowed.clone(),
            input: value(&self.input),
            output: value(&self.output),
            gate: self.gate,
            on_reject: self.on_reject.clone(),
            rollback: self.rollback,
            number: value(&self.number),
            action: self.action,
            command: value(&self.command),
            repo: value(&self.repo),
            on_error: self.on_error,
            on_error_value: value(&self.on_error_value),
            original: self.original.clone(),
        }
    }

    /// What the editor cannot save as it is.
    pub(super) fn error(&self, ids: &[String], cx: &App) -> Option<SharedString> {
        let id = self.id_value(cx);
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        if id.is_empty() {
            return Some(tr("ui.catalog.step.id_required"));
        }
        if ids.iter().filter(|other| **other == id).count() > 1 {
            return Some(trf("ui.catalog.step.id_taken", &[("id", id)]));
        }
        let needs_target = matches!(
            self.kind,
            StepType::Agent | StepType::Supervised | StepType::Orchestration
        );
        if needs_target && self.target.trim().is_empty() {
            return Some(tr(match self.kind {
                StepType::Supervised => "ui.catalog.step.supervisor_required",
                StepType::Orchestration => "ui.catalog.step.use_required",
                _ => "ui.catalog.step.agent_required",
            }));
        }
        if self.kind == StepType::Action
            && self.action == ActionKind::RunCommand
            && value(&self.command).is_empty()
        {
            return Some(tr("ui.catalog.step.command_required"));
        }
        let number = value(&self.number);
        let counted = matches!(self.kind, StepType::Loop | StepType::Supervised);
        if counted && !number.is_empty() && number.parse::<u32>().map_or(true, |n| n == 0) {
            return Some(tr("ui.catalog.step.number_invalid"));
        }
        let on_error = value(&self.on_error_value);
        match self.on_error {
            ErrorChoice::Retry if on_error.parse::<u32>().map_or(true, |n| n == 0) => {
                Some(tr("ui.catalog.step.retry_invalid"))
            }
            ErrorChoice::Goto if on_error.is_empty() => Some(tr("ui.catalog.step.goto_required")),
            _ => None,
        }
    }
}

impl OrchForm {
    pub(super) fn new(base: Orchestration, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        // Several lines: a description often explains when to pick the orchestration.
        let text = base.description.clone().unwrap_or_default();
        let description = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder(tr("ui.catalog.orch.description_placeholder"));
            state.set_value(text, window, cx);
            state
        });
        cx.subscribe_in(
            &description,
            window,
            |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        let steps = base
            .steps
            .iter()
            .map(|step| StepRow::new(StepDraft::from_step(step), window, cx))
            .collect();
        Self {
            base,
            description,
            steps,
            selected: Some(0),
        }
    }

    pub(super) fn def(&self, cx: &App) -> Orchestration {
        let mut def = self.base.clone();
        let description = self.description.read(cx).value().trim().to_owned();
        def.description = (!description.is_empty()).then_some(description);
        def.steps = self.steps.iter().map(|s| s.draft(cx).to_step()).collect();
        def
    }

    pub(super) fn ids(&self, cx: &App) -> Vec<String> {
        self.steps.iter().map(|s| s.id_value(cx)).collect()
    }

    /// `(step index, message)`; no step at all counts on the first index.
    pub(super) fn errors(&self, cx: &App) -> Vec<(usize, SharedString)> {
        if self.steps.is_empty() {
            return vec![(0, tr("ui.catalog.step.none"))];
        }
        let ids = self.ids(cx);
        self.steps
            .iter()
            .enumerate()
            .filter_map(|(ix, s)| s.error(&ids, cx).map(|e| (ix, e)))
            .collect()
    }
}

pub(super) fn form_mut(shell: &mut Shell) -> Option<&mut OrchForm> {
    shell
        .orchestrations
        .doc
        .as_mut()
        .and_then(|d| d.form.as_mut())
}

pub(super) fn step_mut(shell: &mut Shell, ix: usize) -> Option<&mut StepRow> {
    form_mut(shell).and_then(|f| f.steps.get_mut(ix))
}

// ---------------------------------------------------------------- steps

pub(super) fn add_step(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let agent = shell
        .orchestrations
        .agents
        .first()
        .cloned()
        .unwrap_or_default();
    let Some(form) = form_mut(shell) else { return };
    let ids = form.ids(cx);
    let mut step = StepDraft::new(StepType::Agent, draft::next_step_id(&ids));
    step.target = agent;
    let at = form.selected.map_or(form.steps.len(), |ix| ix + 1);
    let row = StepRow::new(step, window, cx);
    form.steps.insert(at, row);
    form.selected = Some(at);
    cx.notify();
}

pub(super) fn move_step(shell: &mut Shell, ix: usize, down: bool, cx: &mut Context<Shell>) {
    let Some(form) = form_mut(shell) else { return };
    let other = if down { ix + 1 } else { ix.wrapping_sub(1) };
    if other < form.steps.len() {
        form.steps.swap(ix, other);
        form.selected = Some(other);
    }
    cx.notify();
}

pub(super) fn remove_step(shell: &mut Shell, ix: usize, cx: &mut Context<Shell>) {
    let Some(form) = form_mut(shell) else { return };
    if ix < form.steps.len() {
        form.steps.remove(ix);
        form.selected = if form.steps.is_empty() {
            None
        } else {
            Some(ix.min(form.steps.len() - 1))
        };
    }
    cx.notify();
}
