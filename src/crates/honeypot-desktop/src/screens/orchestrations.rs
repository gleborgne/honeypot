//! Orchestrations: the files seen from the project filter, and an editor for one of them. The
//! editor shows one file in two views over one draft: a step editor next to the flow summary,
//! and the raw YAML checked by the service as you type. One Save, one unsaved-changes guard,
//! one conflict flow. Saving from the step editor writes the changes onto the text, so the
//! comments and the keys the editor does not show stay.

use std::time::Duration;

use gpui_kit::component::input::{Editor, Input, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_config::model::{ActionKind, GateKind, Orchestration, Step};
use honeypot_core::ProjectId;

use super::agents::{name_problem, source_choice};
use super::catalog_kit::*;
use crate::app::Shell;
use honeypot_client::Scope;
use honeypot_client::config::{
    DeleteOutcome, NewOrchestrationSource, ORCHESTRATION_TEMPLATES, OrchestrationFile, Saved,
    WriteOutcome,
};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, ErrorChoice, StepDraft, StepType};
use honeypot_view::viewmodel::TagKind;

#[derive(Default)]
pub struct OrchState {
    list: Vec<OrchestrationSummary>,
    /// Names of the agents seen from the filter: the step editor's pickers.
    agents: Vec<String>,
    seen_from: Option<Option<ProjectId>>,
    doc: Option<OrchDoc>,
    opening: bool,
    pending: Option<Pending>,
    new: Option<NewDialog>,
    delete: Option<DeleteDialog>,
    demo: Option<String>,
    demo_taken: bool,
}

struct OrchDoc {
    doc: Doc,
    /// `None` while the text does not read as an orchestration: only the YAML view works.
    form: Option<OrchForm>,
}

/// The step editor. `base` is the orchestration it was filled from: inputs, outputs,
/// overrides and the inner steps of loops travel in it untouched.
struct OrchForm {
    base: Orchestration,
    description: Entity<TextareaState>,
    steps: Vec<StepRow>,
    selected: Option<usize>,
}

/// One step as the editor shows it: choices as values, text fields as inputs.
struct StepRow {
    kind: StepType,
    gate: GateKind,
    action: ActionKind,
    on_error: ErrorChoice,
    on_reject: Option<String>,
    rollback: bool,
    target: String,
    allowed: Vec<String>,
    id: Entity<InputState>,
    input: Entity<InputState>,
    output: Entity<InputState>,
    number: Entity<InputState>,
    command: Entity<InputState>,
    repo: Entity<InputState>,
    on_error_value: Entity<InputState>,
    original: Option<Step>,
}

impl StepRow {
    fn new(d: StepDraft, window: &mut Window, cx: &mut Context<Shell>) -> Self {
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

    fn id_value(&self, cx: &App) -> String {
        self.id.read(cx).value().trim().to_owned()
    }

    fn draft(&self, cx: &App) -> StepDraft {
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
    fn error(&self, ids: &[String], cx: &App) -> Option<SharedString> {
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
    fn new(base: Orchestration, window: &mut Window, cx: &mut Context<Shell>) -> Self {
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

    fn def(&self, cx: &App) -> Orchestration {
        let mut def = self.base.clone();
        let description = self.description.read(cx).value().trim().to_owned();
        def.description = (!description.is_empty()).then_some(description);
        def.steps = self.steps.iter().map(|s| s.draft(cx).to_step()).collect();
        def
    }

    fn ids(&self, cx: &App) -> Vec<String> {
        self.steps.iter().map(|s| s.id_value(cx)).collect()
    }

    /// `(step index, message)`; no step at all counts on the first index.
    fn errors(&self, cx: &App) -> Vec<(usize, SharedString)> {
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

impl OrchDoc {
    fn dirty(&self, cx: &App) -> bool {
        let text_changed = self.doc.text(cx) != self.doc.base_text;
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => text_changed || form.def(cx) != form.base,
            _ => text_changed,
        }
    }

    /// The text a save writes: in the step editor, its changes written onto the text.
    fn save_text(&self, cx: &App) -> String {
        let text = self.doc.text(cx);
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => {
                let def = form.def(cx);
                if def == form.base {
                    text
                } else {
                    draft::render(&text, &def)
                }
            }
            _ => text,
        }
    }
}

fn source_of(item: OrchestrationFile) -> DocSource {
    DocSource {
        name: item.name,
        location: item.project,
        scope: item.scope,
        path: item.path,
        hash: item.hash,
        text: item.text,
        used_by: item.used_by,
        tasks: item.tasks,
    }
}

fn form_mut(shell: &mut Shell) -> Option<&mut OrchForm> {
    shell
        .orchestrations
        .doc
        .as_mut()
        .and_then(|d| d.form.as_mut())
}

fn step_mut(shell: &mut Shell, ix: usize) -> Option<&mut StepRow> {
    form_mut(shell).and_then(|f| f.steps.get_mut(ix))
}

fn new_dialog_of(shell: &mut Shell) -> Option<&mut NewDialog> {
    shell.orchestrations.new.as_mut()
}

/// Icon and colors of a kind of step.
fn kind_look(kind: StepType) -> (AppIcon, u32, u32) {
    match kind {
        StepType::Agent => (AppIcon::Agent, theme::RUNNING_BG, theme::RUNNING_TEXT),
        StepType::HumanGate => (AppIcon::HumanGate, theme::KIND_REVIEW_BG, 0x4E3591),
        StepType::Supervised => (AppIcon::Supervised, theme::SUCCESS_BG, theme::SUCCESS_TEXT),
        StepType::Loop => (AppIcon::Loop, 0xFBEFD6, theme::ACCENT_TEXT_ON_SOFT),
        StepType::Action => (
            AppIcon::Action,
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
        ),
        StepType::Orchestration => (
            AppIcon::Workflow,
            theme::KIND_QUESTION_BG,
            theme::RUNNING_TEXT,
        ),
    }
}

fn template_keys(template: &str) -> (&'static str, &'static str) {
    match template {
        "plan-then-build" => (
            "ui.catalog.template.plan_then_build",
            "ui.catalog.template.plan_then_build_hint",
        ),
        _ => (
            "ui.catalog.template.single_agent",
            "ui.catalog.template.single_agent_hint",
        ),
    }
}

// ---------------------------------------------------------------- loading and opening

pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let project = shell.project.clone();
    let result = shell.store.client.orchestrations_in(project.as_ref());
    if let Some(list) = shell.store.keep(result) {
        shell.orchestrations.list = list;
    }
    let result = shell.store.client.agents(project.as_ref());
    if let Some(agents) = shell.store.keep(result) {
        let mut names: Vec<String> = agents.into_iter().map(|a| a.name).collect();
        names.dedup();
        shell.orchestrations.agents = names;
    }
    let st = &mut shell.orchestrations;
    if !st.demo_taken {
        st.demo_taken = true;
        st.demo = take_demo("orch");
    }
    if st.seen_from.as_ref() != Some(&project) {
        st.seen_from = Some(project);
        if st.doc.as_ref().is_none_or(|d| !d.dirty(cx)) {
            st.doc = None;
        }
    }
    let st = &shell.orchestrations;
    if st.doc.is_none() && !st.opening && st.new.is_none() {
        let wanted = match st.demo.as_deref() {
            Some("orch-long") => st.list.iter().find(|o| o.id.len() > 30),
            Some("orch-delete") => st.list.iter().find(|o| o.id == "adversarial-review"),
            _ => None,
        };
        if let Some(name) = wanted.or(st.list.first()).map(|o| o.id.clone()) {
            open(shell, name, window, cx);
        }
    }
}

fn open(shell: &mut Shell, name: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.orchestrations.opening = true;
    let project = shell.project.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.orchestration_file(&name, project.as_ref()),
        |shell, item, window, cx| {
            shell.orchestrations.opening = false;
            let Some(item) = item else { return };
            let mut doc = Doc::new(source_of(item), yaml_changed, window, cx);
            let form = build_form(&mut doc, window, cx);
            shell.orchestrations.doc = Some(OrchDoc { doc, form });
            apply_demo(shell, window, cx);
            cx.notify();
        },
    );
}

/// The step editor of the file as read, or the YAML view with the reason it cannot show it.
fn build_form(doc: &mut Doc, window: &mut Window, cx: &mut Context<Shell>) -> Option<OrchForm> {
    match draft::parse_orchestration(&doc.base_text) {
        Ok(def) => Some(OrchForm::new(def, window, cx)),
        Err(problem) => {
            doc.view = ViewMode::Yaml;
            doc.problems = vec![Problem::local(&problem)];
            None
        }
    }
}

fn request(shell: &mut Shell, next: Pending, window: &mut Window, cx: &mut Context<Shell>) {
    let dirty = shell
        .orchestrations
        .doc
        .as_ref()
        .is_some_and(|d| d.dirty(cx));
    if dirty {
        shell.orchestrations.pending = Some(next);
        cx.notify();
    } else {
        go_on(shell, next, window, cx);
    }
}

fn go_on(shell: &mut Shell, next: Pending, window: &mut Window, cx: &mut Context<Shell>) {
    shell.orchestrations.pending = None;
    match next {
        Pending::Open(name) => {
            shell.orchestrations.doc = None;
            open(shell, name, window, cx);
        }
        Pending::Discard => discard(shell, window, cx),
        Pending::New => open_new(shell, None, window, cx),
    }
    cx.notify();
}

fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    let text = d.doc.base_text.clone();
    d.doc.set_text(text, window, cx);
    d.doc.problems.clear();
    d.doc.generation += 1;
    show_squiggles(&d.doc.yaml, &[], cx);
    let view = d.doc.view;
    d.form = build_form(&mut d.doc, window, cx);
    if d.form.is_some() {
        d.doc.view = view;
    }
    cx.notify();
}

// ---------------------------------------------------------------- the two views

fn yaml_changed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    d.doc.saved = false;
    d.doc.generation += 1;
    let generation = d.doc.generation;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(600))
            .await;
        let _ = this.update_in(cx, |shell, window, cx| {
            check_yaml(shell, generation, window, cx)
        });
    })
    .detach();
    cx.notify();
}

/// Asks the service what is wrong with the YAML view's text (nothing is written).
fn check_yaml(shell: &mut Shell, generation: u64, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    let text = d.doc.text(cx);
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    // The name cannot change: said here, before the service's own checks.
    if let Ok(def) = draft::parse_orchestration(&text)
        && def.name != name
    {
        let problems = vec![name_problem(&name, &text)];
        set_problems(shell, generation, problems, cx);
        return;
    }
    call_soft(
        shell,
        window,
        cx,
        move |client| client.validate_orchestration(location.as_ref(), Some(&name), &text),
        move |shell, diagnostics, _, cx| {
            if let Some(diagnostics) = diagnostics {
                let problems = diagnostics.iter().map(Problem::from_service).collect();
                set_problems(shell, generation, problems, cx);
            }
        },
    );
}

fn set_problems(
    shell: &mut Shell,
    generation: u64,
    problems: Vec<Problem>,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    d.doc.problems = problems;
    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
    cx.notify();
}

fn switch_view(shell: &mut Shell, view: ViewMode, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if d.doc.view == view {
        return;
    }
    match view {
        ViewMode::Yaml => {
            let text = d.save_text(cx);
            if text != d.doc.text(cx) {
                d.doc.set_text(text, window, cx);
            }
            d.doc.view = ViewMode::Yaml;
            d.doc.generation += 1;
            let generation = d.doc.generation;
            check_yaml(shell, generation, window, cx);
        }
        ViewMode::Form => {
            let text = d.doc.text(cx);
            match draft::parse_orchestration(&text) {
                Err(problem) => {
                    d.doc.problems = vec![Problem::local(&problem)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                }
                Ok(def) if def.name != d.doc.name => {
                    d.doc.problems = vec![name_problem(&d.doc.name, &text)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                }
                Ok(def) => {
                    if d.form.as_ref().is_none_or(|f| f.base != def) {
                        d.form = Some(OrchForm::new(def, window, cx));
                    }
                    d.doc.view = ViewMode::Form;
                }
            }
        }
    }
    cx.notify();
}

// ---------------------------------------------------------------- save

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    if let (ViewMode::Form, Some(form)) = (&d.doc.view, &d.form)
        && !form.errors(cx).is_empty()
    {
        return;
    }
    let text = d.save_text(cx);
    if let Ok(def) = draft::parse_orchestration(&text)
        && def.name != d.doc.name
    {
        d.doc.problems = vec![name_problem(&d.doc.name, &text)];
        cx.notify();
        return;
    }
    d.doc.saving = true;
    d.doc.conflict = None;
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    let hash = d.doc.hash.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.save_orchestration(&name, location.as_ref(), &hash, &text),
        saved,
    );
    cx.notify();
}

fn saved(
    shell: &mut Shell,
    outcome: Option<WriteOutcome<Saved>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    d.doc.saving = false;
    match outcome {
        None => {}
        Some(WriteOutcome::Conflict { current_hash }) => d.doc.conflict = Some(current_hash),
        Some(WriteOutcome::Invalid(diagnostics)) => {
            d.doc.problems = diagnostics.iter().map(Problem::from_service).collect();
            show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
        }
        Some(WriteOutcome::Saved(_)) => {
            d.doc.saved = true;
            d.doc.problems.clear();
            reread(shell, window, cx);
        }
    }
    cx.notify();
}

fn reread(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.orchestration_file(&name, location.as_ref()),
        |shell, item, window, cx| {
            let Some(item) = item else { return };
            let Some(d) = shell.orchestrations.doc.as_mut() else {
                return;
            };
            let saved = d.doc.saved;
            let view = d.doc.view;
            let selected = d.form.as_ref().and_then(|f| f.selected);
            d.doc.reset(source_of(item), window, cx);
            d.doc.saved = saved;
            show_squiggles(&d.doc.yaml, &[], cx);
            d.form = build_form(&mut d.doc, window, cx);
            if let Some(form) = d.form.as_mut() {
                d.doc.view = view;
                form.selected = selected.filter(|ix| *ix < form.steps.len());
            }
            cx.notify();
        },
    );
}

fn overwrite(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_mut() else {
        return;
    };
    match d.doc.conflict.take() {
        Some(Some(current)) => {
            d.doc.hash = current;
            save(shell, window, cx);
        }
        Some(None) => {
            d.doc.saving = true;
            let location = d.doc.location.clone();
            let source = NewOrchestrationSource::Text(d.save_text(cx));
            call_soft(
                shell,
                window,
                cx,
                move |client| client.create_orchestration(location.as_ref(), &source),
                saved,
            );
        }
        None => {}
    }
    cx.notify();
}

// ---------------------------------------------------------------- steps

fn add_step(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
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

fn move_step(shell: &mut Shell, ix: usize, down: bool, cx: &mut Context<Shell>) {
    let Some(form) = form_mut(shell) else { return };
    let other = if down { ix + 1 } else { ix.wrapping_sub(1) };
    if other < form.steps.len() {
        form.steps.swap(ix, other);
        form.selected = Some(other);
    }
    cx.notify();
}

fn remove_step(shell: &mut Shell, ix: usize, cx: &mut Context<Shell>) {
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

// ---------------------------------------------------------------- new and delete

fn open_new(
    shell: &mut Shell,
    copy_of: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let source = match &copy_of {
        Some(name) => NewSource::Copy(name.clone()),
        None => NewSource::Template("single-agent".into()),
    };
    let location = match &copy_of {
        Some(_) => shell
            .orchestrations
            .doc
            .as_ref()
            .and_then(|d| d.doc.location.clone()),
        None => shell.project.clone(),
    };
    let mut dialog = NewDialog::new(
        source,
        location,
        tr("ui.catalog.new.orch_placeholder"),
        window,
        cx,
    );
    dialog.agent = shell.orchestrations.agents.first().cloned();
    if let Some(name) = copy_of {
        let suggestion = format!("{name}-2");
        dialog
            .name
            .update(cx, |s, cx| s.set_value(suggestion, window, cx));
    }
    shell.orchestrations.new = Some(dialog);
    cx.notify();
}

fn taken(shell: &Shell) -> Vec<(Option<ProjectId>, String)> {
    shell
        .orchestrations
        .list
        .iter()
        .map(|o| {
            let location = match o.scope {
                Scope::Global => None,
                Scope::Project => shell.project.clone(),
            };
            (location, o.id.clone())
        })
        .collect()
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let taken = taken(shell);
    let from_project = shell
        .orchestrations
        .doc
        .as_ref()
        .and_then(|d| d.doc.location.clone());
    let Some(dialog) = shell.orchestrations.new.as_mut() else {
        return;
    };
    if let Some(problem) = dialog.name_problem(&taken, cx) {
        dialog.error = Some(problem);
        cx.notify();
        return;
    }
    let name = dialog.name_value(cx);
    let source = match &dialog.source {
        NewSource::Template(template) => NewOrchestrationSource::Template {
            template: template.clone(),
            name: name.clone(),
            agent: dialog.agent.clone(),
        },
        NewSource::Copy(from) => NewOrchestrationSource::Duplicate {
            from: from.clone(),
            from_project,
            name: name.clone(),
        },
    };
    dialog.busy = true;
    dialog.error = None;
    let location = dialog.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.create_orchestration(location.as_ref(), &source),
        move |shell, outcome, window, cx| {
            let Some(dialog) = shell.orchestrations.new.as_mut() else {
                return;
            };
            dialog.busy = false;
            match outcome {
                None => {}
                Some(WriteOutcome::Saved(_)) => {
                    shell.orchestrations.new = None;
                    shell.orchestrations.doc = None;
                    open(shell, name, window, cx);
                }
                Some(WriteOutcome::Conflict { .. }) => {
                    dialog.error = Some(tr("ui.catalog.new.exists").to_string());
                }
                Some(WriteOutcome::Invalid(diagnostics)) => {
                    dialog.error = diagnostics.first().map(|d| d.text());
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

fn ask_delete(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return;
    };
    shell.orchestrations.delete = Some(DeleteDialog {
        name: d.doc.name.clone(),
        location: d.doc.location.clone(),
        used_by: d.doc.used_by.clone(),
        acknowledged: false,
        busy: false,
    });
    cx.notify();
}

fn confirm_delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.orchestrations.delete.as_mut() else {
        return;
    };
    let force = !dialog.used_by.is_empty();
    if force && !dialog.acknowledged {
        return;
    }
    dialog.busy = true;
    let name = dialog.name.clone();
    let location = dialog.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.delete_orchestration(&name, location.as_ref(), force),
        |shell, outcome, _, cx| {
            match outcome {
                None => {
                    if let Some(dialog) = shell.orchestrations.delete.as_mut() {
                        dialog.busy = false;
                    }
                }
                Some(DeleteOutcome::Deleted) => {
                    shell.orchestrations.delete = None;
                    shell.orchestrations.doc = None;
                }
                Some(DeleteOutcome::InUse(used_by)) => {
                    if let Some(dialog) = shell.orchestrations.delete.as_mut() {
                        dialog.busy = false;
                        dialog.used_by = used_by;
                        dialog.acknowledged = false;
                    }
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

// ---------------------------------------------------------------- demo states (mock)

fn apply_demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(demo) = shell.orchestrations.demo.take() else {
        return;
    };
    match demo.as_str() {
        "orch-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "orch-invalid" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.orchestrations.doc.as_mut() {
                let text = d
                    .doc
                    .text(cx)
                    .replacen("agent: analyst", "agent: architecte", 1);
                d.doc.set_text(text, window, cx);
                d.doc.generation += 1;
                let generation = d.doc.generation;
                check_yaml(shell, generation, window, cx);
            }
        }
        "orch-form-error" => {
            add_step(shell, window, cx);
            if let Some(form) = form_mut(shell)
                && let Some(ix) = form.selected
            {
                let row = &mut form.steps[ix];
                row.kind = StepType::Action;
                row.action = ActionKind::RunCommand;
            }
        }
        "orch-new" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.orchestrations.new.as_mut() {
                dialog.source = NewSource::Template("plan-then-build".into());
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("refonte-api", window, cx));
            }
        }
        "orch-delete" => ask_delete(shell, cx),
        "orch-conflict" => {
            if let Some(form) = form_mut(shell) {
                form.description.update(cx, |s, cx| {
                    s.set_value("Ship a feature, reviewed twice.", window, cx)
                });
            }
            if let Some(d) = shell.orchestrations.doc.as_mut() {
                d.doc.hash = "changed-elsewhere".into();
            }
            save(shell, window, cx);
        }
        "orch-guard" => {
            if let Some(form) = form_mut(shell) {
                form.description.update(cx, |s, cx| {
                    s.set_value("Ship a feature, reviewed twice.", window, cx)
                });
            }
            shell.orchestrations.pending = Some(Pending::Open("bugfix".into()));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- render

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let dirty = shell
        .orchestrations
        .doc
        .as_ref()
        .is_some_and(|d| d.dirty(cx));
    let open_name = shell
        .orchestrations
        .doc
        .as_ref()
        .map(|d| d.doc.name.clone());
    let mut rows = Vec::new();
    for (ix, orch) in shell.orchestrations.list.iter().enumerate() {
        let selected = open_name.as_deref() == Some(orch.id.as_str());
        let subtitle = if orch.description.is_empty() {
            trn("ui.catalog.orch.steps_count", orch.steps.len()).to_string()
        } else {
            orch.description.clone()
        };
        let mut tags = Vec::new();
        if orch.scope == Scope::Project {
            tags.push(tag(tr("ui.scope.project"), TagKind::Info));
        }
        if !orch.valid {
            tags.push(tag(tr("ui.orch.invalid"), TagKind::Bad));
        }
        let name = orch.id.clone();
        rows.push(
            list_row(
                SharedString::from(format!("orch-{ix}")),
                orch.id.clone(),
                subtitle,
                tags,
                selected,
                selected && dirty,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.orchestrations.doc.as_ref().map(|d| &d.doc.name) != Some(&name) {
                    request(this, Pending::Open(name.clone()), window, cx);
                }
            }))
            .into_any_element(),
        );
    }
    let empty = shell.orchestrations.list.is_empty().then(|| {
        div()
            .px_2()
            .py_3()
            .child(muted(tr("ui.orch.empty")))
            .into_any_element()
    });
    let list = list_column(
        "orch-list",
        trn("ui.orch.count", shell.orchestrations.list.len()),
        tr("ui.catalog.orch.new"),
        |this, window, cx| request(this, Pending::New, window, cx),
        rows,
        empty,
        cx,
    );
    let body = if shell.orchestrations.doc.is_some() {
        detail(shell, dirty, cx)
    } else {
        page_scroller("orch-page", empty_page(shell, cx))
    };
    let mut root = div().relative().size_full().flex().child(list).child(body);
    if shell.orchestrations.new.is_some() {
        root = root.child(new_dialog(shell, cx));
    }
    if shell.orchestrations.delete.is_some() {
        root = root.child(delete_dialog(shell, cx));
    }
    root.into_any_element()
}

fn empty_page(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let page = div().w_full().max_w(px(640.)).p_6().pt(px(80.));
    if shell.orchestrations.opening || !shell.orchestrations.list.is_empty() {
        return page.child(muted(tr("ui.catalog.loading")));
    }
    page.child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_center()
            .child(icon_colored(
                AppIcon::Workflow,
                ICON_EMPTY,
                theme::TEXT_SUBTLE,
            ))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.catalog.orch.empty_title")),
            )
            .child(muted(tr("ui.catalog.orch.empty_body")))
            .child(
                button(
                    "orch-empty-new",
                    tr("ui.catalog.orch.new"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| open_new(this, None, window, cx))),
            ),
    )
}

fn detail(shell: &mut Shell, dirty: bool, cx: &mut Context<Shell>) -> AnyElement {
    let pending = shell.orchestrations.pending.clone();
    let agents = shell.orchestrations.agents.clone();
    let others: Vec<String> = shell
        .orchestrations
        .list
        .iter()
        .map(|o| o.id.clone())
        .collect();
    let Some(d) = shell.orchestrations.doc.as_ref() else {
        return div().into_any_element();
    };
    let doc = &d.doc;
    let form_errors = d.form.as_ref().map(|f| f.errors(cx)).unwrap_or_default();
    let blocked = match doc.view {
        ViewMode::Form => !form_errors.is_empty(),
        ViewMode::Yaml => doc.problems.iter().any(|p| !p.warning),
    };
    let (save_btn, usable) = save_button("orch-save", dirty, doc.saving, blocked);
    let save_btn = if usable {
        save_btn.on_click(cx.listener(|this, _, window, cx| save(this, window, cx)))
    } else {
        save_btn
    };
    let path = doc.path.display().to_string();
    let name = doc.name.clone();
    let actions = div()
        .flex()
        .items_center()
        .gap_1()
        .flex_none()
        .child(
            icon_button(
                "orch-duplicate",
                AppIcon::Duplicate,
                tr("ui.catalog.duplicate"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                open_new(this, Some(name.clone()), window, cx)
            })),
        )
        .child(
            icon_button(
                "orch-open-editor",
                AppIcon::OpenTask,
                tr("ui.agents.open_editor"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Err(reason) = crate::editor::open(&path) {
                    this.store.error = Some(reason);
                }
                cx.notify();
            })),
        )
        .child(
            icon_button(
                "orch-delete",
                AppIcon::Trash,
                tr("ui.catalog.delete.action"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, _, cx| ask_delete(this, cx))),
        );
    let save_bar = div()
        .flex()
        .items_center()
        .gap_2()
        .children(save_status(
            dirty,
            doc.saved,
            match doc.view {
                ViewMode::Form => form_errors.len(),
                ViewMode::Yaml => doc.problems.iter().filter(|p| !p.warning).count(),
            },
        ))
        .child(if dirty && !doc.saving {
            icon_button(
                "orch-discard",
                AppIcon::Rollback,
                tr("ui.catalog.discard"),
                IconBtnKind::Ghost,
            )
            .on_click(
                cx.listener(|this, _, window, cx| request(this, Pending::Discard, window, cx)),
            )
        } else {
            icon_button_disabled("orch-discard", AppIcon::Rollback, tr("ui.catalog.discard"))
        })
        .child(save_btn);

    let head = editor_head(
        icon_badge(
            AppIcon::Workflow,
            theme::KIND_QUESTION_BG,
            theme::RUNNING_TEXT,
        ),
        doc.name.clone(),
        doc_meta(doc),
        used_by_row(
            "ui.catalog.used_by.label_feminine",
            &doc.used_by,
            &doc.tasks,
        ),
        actions,
        save_bar,
        1180.,
    );
    let mut page = div()
        .w_full()
        .max_w(px(1180.))
        .flex()
        .flex_col()
        .gap_4()
        .p_6();

    if let Some(pending) = &pending {
        page = page.child(pending_banner(
            &doc.name,
            pending,
            |this, window, cx| {
                if let Some(next) = this.orchestrations.pending.take() {
                    go_on(this, next, window, cx);
                }
            },
            |this, _, cx| {
                this.orchestrations.pending = None;
                cx.notify();
            },
            cx,
        ));
    }
    if let Some(conflict) = &doc.conflict {
        page = page.child(conflict_banner(
            conflict.is_none(),
            |this, window, cx| {
                if let Some(d) = this.orchestrations.doc.as_mut() {
                    d.doc.conflict = None;
                    d.doc.saved = false;
                }
                reread(this, window, cx);
            },
            overwrite,
            cx,
        ));
    }

    page = page.child(view_switch("orch-view", doc.view, cx, switch_view));

    // The flow: the editor's steps, or the YAML text's when it reads.
    let steps = match (&doc.view, &d.form) {
        (ViewMode::Form, Some(form)) => Some(form.def(cx).steps),
        _ => draft::parse_orchestration(&doc.text(cx))
            .ok()
            .map(|o| o.steps),
    };
    let flow = flow_column(steps.as_deref(), cx);

    let main = match doc.view {
        ViewMode::Form => match &d.form {
            Some(form) => {
                let mut main = div().flex().flex_col().gap_4();
                if draft::has_comments(&doc.base_text) {
                    main = main.child(quiet_line(tr("ui.catalog.comments_kept")));
                }
                if !form.base.overrides.is_empty()
                    || !form.base.inputs.is_empty()
                    || !form.base.outputs.is_empty()
                {
                    main = main.child(quiet_line(tr("ui.catalog.orch.yaml_only")));
                }
                if !doc.problems.is_empty() {
                    main = main.child(problems(&doc.problems, cx));
                }
                main.child(form_view(
                    form,
                    &doc.name,
                    &agents,
                    &others,
                    &form_errors,
                    cx,
                ))
            }
            None => div(),
        },
        ViewMode::Yaml => {
            let mut main = div().flex().flex_col().gap_3();
            if d.form.is_none() {
                main = main.child(quiet_line(tr("ui.catalog.form_unavailable")));
            }
            main = main.child(
                div()
                    .rounded(theme::radius())
                    .overflow_hidden()
                    .child(Editor::new(&doc.yaml).h(px(520.)).bordered(true)),
            );
            if doc.problems.is_empty() {
                main.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::SUCCESS_TEXT))
                        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
                        .child(tr("ui.catalog.yaml_ok")),
                )
            } else {
                main.child(problems(&doc.problems, cx))
            }
        }
    };
    page = page.child(
        div()
            .flex()
            .items_start()
            .gap_5()
            .child(div().flex_1().min_w_0().child(main))
            .child(flow),
    );
    editor_frame("orch-page", head, page)
}

fn problems(list: &[Problem], cx: &mut Context<Shell>) -> Div {
    problem_list(
        "orch-problem",
        list,
        |this, line, column, window, cx| {
            if let Some(d) = this.orchestrations.doc.as_mut() {
                if d.doc.view == ViewMode::Form {
                    switch_view(this, ViewMode::Yaml, window, cx);
                }
                if let Some(d) = this.orchestrations.doc.as_mut() {
                    d.doc.go_to(line, column, window, cx);
                }
            }
            cx.notify();
        },
        cx,
    )
}

/// The steps in order, as a vertical flow; loops show their inner steps indented.
fn flow_column(steps: Option<&[Step]>, _cx: &mut Context<Shell>) -> Div {
    let mut column = div()
        .w(relative(0.3))
        .min_w(px(220.))
        .max_w(px(320.))
        .flex_none()
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .child(section_label(tr("ui.catalog.orch.flow")));
    match steps {
        None => column.child(muted(tr("ui.catalog.orch.flow_unavailable"))),
        Some([]) => column.child(muted(tr("ui.catalog.step.none"))),
        Some(steps) => {
            for (ix, step) in draft::flow(steps).iter().enumerate() {
                if ix > 0 {
                    column = column.child(
                        div()
                            .ml(px(13.))
                            .w(px(1.))
                            .h(px(10.))
                            .bg(c(theme::BORDER_STRONG)),
                    );
                }
                column = column.child(flow_item(step));
            }
            column
        }
    }
}

fn flow_item(step: &draft::FlowStep) -> Div {
    let (glyph, bg, fg) = kind_look(step.kind);
    let detail = if step.detail.is_empty() {
        tr(step.kind.key()).to_string()
    } else {
        format!("{} · {}", tr(step.kind.key()), step.detail)
    };
    let mut item = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(icon_badge(glyph, bg, fg))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(step.id.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(detail),
                    ),
            ),
    );
    if !step.inner.is_empty() {
        let mut inner = div()
            .ml(px(13.))
            .pl_3()
            .border_l_1()
            .border_color(c(theme::BORDER_STRONG))
            .flex()
            .flex_col()
            .gap_2();
        for child in &step.inner {
            inner = inner.child(flow_item(child));
        }
        item = item.child(inner);
    }
    item
}

fn form_view(
    form: &OrchForm,
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    errors: &[(usize, SharedString)],
    cx: &mut Context<Shell>,
) -> Div {
    let ids = form.ids(cx);
    let about = form_section(
        tr("ui.catalog.orch.section_about"),
        field(
            tr("ui.catalog.orch.description"),
            Some(tr("ui.catalog.orch.description_hint")),
            Textarea::new(&form.description),
        ),
    );
    let mut list = div().flex().flex_col().gap_2();
    if form.steps.is_empty() {
        list = list.child(muted(tr("ui.catalog.step.none")));
    }
    let count = form.steps.len();
    for (ix, row) in form.steps.iter().enumerate() {
        let error = errors
            .iter()
            .find(|(i, _)| *i == ix)
            .map(|(_, e)| e.clone());
        let open = form.selected == Some(ix);
        list = list.child(step_card(
            ix,
            count,
            row,
            open,
            error,
            &ids,
            name,
            agents,
            orchestrations,
            cx,
        ));
    }
    list = list.child(
        div()
            .id("orch-step-add")
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .py_2()
            .rounded(theme::radius_small())
            .border_1()
            .border_dashed()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(icon(AppIcon::Plus, ICON_SMALL))
            .child(tr("ui.catalog.step.add"))
            .on_click(cx.listener(|this, _, window, cx| add_step(this, window, cx))),
    );
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(about)
        .child(form_section(
            trn("ui.catalog.orch.steps_count", count),
            list,
        ))
}

#[allow(clippy::too_many_arguments)]
fn step_card(
    ix: usize,
    count: usize,
    row: &StepRow,
    open: bool,
    error: Option<SharedString>,
    ids: &[String],
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (glyph, bg, fg) = kind_look(row.kind);
    let id = row.id_value(cx);
    let summary = match row.kind {
        StepType::Agent | StepType::Supervised | StepType::Orchestration => {
            format!("{} · {}", tr(row.kind.key()), row.target)
        }
        StepType::Action => format!(
            "{} · {}",
            tr(row.kind.key()),
            tr(draft::action_key(row.action))
        ),
        _ => tr(row.kind.key()).to_string(),
    };
    let tools = div()
        .flex()
        .items_center()
        .gap_0p5()
        .flex_none()
        .child(if ix > 0 {
            icon_button(
                SharedString::from(format!("orch-step-up-{ix}")),
                AppIcon::MoveUp,
                tr("ui.catalog.step.up"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| move_step(this, ix, false, cx)))
        } else {
            icon_button_disabled(
                SharedString::from(format!("orch-step-up-{ix}")),
                AppIcon::MoveUp,
                tr("ui.catalog.step.up"),
            )
        })
        .child(if ix + 1 < count {
            icon_button(
                SharedString::from(format!("orch-step-down-{ix}")),
                AppIcon::MoveDown,
                tr("ui.catalog.step.down"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| move_step(this, ix, true, cx)))
        } else {
            icon_button_disabled(
                SharedString::from(format!("orch-step-down-{ix}")),
                AppIcon::MoveDown,
                tr("ui.catalog.step.down"),
            )
        })
        .child(
            icon_button(
                SharedString::from(format!("orch-step-remove-{ix}")),
                AppIcon::Trash,
                tr("ui.catalog.step.remove"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(move |this, _, _, cx| remove_step(this, ix, cx))),
        );
    let head =
        div()
            .id(SharedString::from(format!("orch-step-head-{ix}")))
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .flex_1()
            .cursor_pointer()
            .child(
                div()
                    .w(px(18.))
                    .flex_none()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(format!("{}", ix + 1)),
            )
            .child(icon_badge(glyph, bg, fg))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(
                        if id.is_empty() {
                            tr("ui.catalog.step.unnamed").to_string()
                        } else {
                            id
                        },
                    ))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(summary),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(form) = form_mut(this) {
                    form.selected = if form.selected == Some(ix) {
                        None
                    } else {
                        Some(ix)
                    };
                }
                cx.notify();
            }));
    let mut card = div()
        .id(SharedString::from(format!("orch-step-{ix}")))
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .border_1()
        .bg(c(theme::SURFACE))
        .border_color(c(if error.is_some() {
            theme::DANGER_BORDER
        } else if open {
            theme::ACCENT
        } else {
            theme::BORDER
        }))
        .child(div().flex().items_center().gap_2().child(head).child(tools));
    if !open {
        if let Some(error) = error {
            card = card.child(field_error(error));
        }
        return card;
    }
    card = card.child(step_fields(ix, row, ids, name, agents, orchestrations, cx));
    if let Some(error) = error {
        card = card.child(field_error(error));
    }
    card
}

/// A row of chips, one per value, the current one selected.
fn chips<T: Clone + PartialEq + 'static>(
    id: &str,
    values: Vec<(T, SharedString)>,
    current: &T,
    set: fn(&mut StepRow, T),
    ix: usize,
    cx: &mut Context<Shell>,
) -> Div {
    let mut row = div().flex().flex_wrap().gap_1p5();
    for (n, (value, label)) in values.into_iter().enumerate() {
        let selected = value == *current;
        row = row.child(
            pick(
                SharedString::from(format!("{id}-{ix}-{n}")),
                label,
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(step) = step_mut(this, ix) {
                    set(step, value.clone());
                }
                cx.notify();
            })),
        );
    }
    row
}

fn names_with(list: &[String], current: &str) -> Vec<(String, SharedString)> {
    let mut names: Vec<String> = list.to_vec();
    if !current.is_empty() && !names.iter().any(|n| n == current) {
        names.push(current.to_owned());
    }
    names.into_iter().map(|n| (n.clone(), n.into())).collect()
}

#[allow(clippy::too_many_arguments)]
fn step_fields(
    ix: usize,
    row: &StepRow,
    ids: &[String],
    name: &str,
    agents: &[String],
    orchestrations: &[String],
    cx: &mut Context<Shell>,
) -> Div {
    let kinds = draft::STEP_TYPES
        .iter()
        .map(|k| (*k, tr(k.key())))
        .collect();
    let mut fields = div()
        .flex()
        .flex_col()
        .gap_3()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(field(
            tr("ui.catalog.step.kind"),
            None,
            chips("orch-kind", kinds, &row.kind, |s, v| s.kind = v, ix, cx),
        ))
        .child(field(
            tr("ui.catalog.step.id"),
            Some(tr("ui.catalog.step.id_hint")),
            Input::new(&row.id),
        ));
    let files = |fields: Div, show: bool| {
        let label = if show {
            "ui.catalog.step.show"
        } else {
            "ui.catalog.step.input"
        };
        let mut f = fields.child(div().flex().gap_3().child(div().flex_1().child(field(
            tr(label),
            Some(tr("ui.catalog.step.files_hint")),
            Input::new(&row.input),
        ))));
        if !show {
            f = f.child(field(
                tr("ui.catalog.step.output"),
                Some(tr("ui.catalog.step.files_hint")),
                Input::new(&row.output),
            ));
        }
        f
    };
    match row.kind {
        StepType::Agent => {
            fields = fields.child(field(
                tr("ui.catalog.step.agent"),
                None,
                chips(
                    "orch-agent",
                    names_with(agents, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
            fields = files(fields, false);
        }
        StepType::Supervised => {
            fields = fields.child(field(
                tr("ui.catalog.step.supervisor"),
                None,
                chips(
                    "orch-supervisor",
                    names_with(agents, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
            let mut allowed = div().flex().flex_wrap().gap_1p5();
            let mut names: Vec<String> = agents.to_vec();
            for extra in &row.allowed {
                if !names.contains(extra) {
                    names.push(extra.clone());
                }
            }
            for (n, agent) in names.into_iter().enumerate() {
                let on = row.allowed.contains(&agent);
                allowed = allowed.child(
                    pick(
                        SharedString::from(format!("orch-allowed-{ix}-{n}")),
                        agent.clone(),
                        on,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(step) = step_mut(this, ix) {
                            if let Some(at) = step.allowed.iter().position(|a| *a == agent) {
                                step.allowed.remove(at);
                            } else {
                                step.allowed.push(agent.clone());
                            }
                        }
                        cx.notify();
                    })),
                );
            }
            fields = fields
                .child(field(
                    tr("ui.catalog.step.allowed"),
                    Some(tr("ui.catalog.step.allowed_hint")),
                    allowed,
                ))
                .child(field(
                    tr("ui.catalog.step.max_agents"),
                    Some(tr("ui.catalog.step.max_agents_hint")),
                    div().w(px(120.)).child(Input::new(&row.number)),
                ));
            fields = files(fields, false);
        }
        StepType::HumanGate => {
            let gates = vec![
                (GateKind::Review, tr("ui.catalog.step.gate_review")),
                (GateKind::Question, tr("ui.catalog.step.gate_question")),
            ];
            fields = fields.child(field(
                tr("ui.catalog.step.gate"),
                None,
                chips("orch-gate", gates, &row.gate, |s, v| s.gate = v, ix, cx),
            ));
            fields = files(fields, true);
            let mut targets = vec![(None, tr("ui.catalog.step.reject_stop"))];
            let own = ids.get(ix).cloned().unwrap_or_default();
            for other in ids.iter().filter(|i| **i != own && !i.is_empty()) {
                targets.push((
                    Some(other.clone()),
                    trf("ui.catalog.step.reject_goto", &[("step", other.clone())]),
                ));
            }
            fields = fields.child(field(
                tr("ui.catalog.step.on_reject"),
                None,
                chips(
                    "orch-reject",
                    targets,
                    &row.on_reject,
                    |s, v| s.on_reject = v,
                    ix,
                    cx,
                ),
            ));
            if row.on_reject.is_some() {
                let rollback = vec![
                    (false, tr("ui.catalog.step.rollback_off")),
                    (true, tr("ui.catalog.step.rollback_on")),
                ];
                fields = fields.child(field(
                    tr("ui.catalog.step.rollback"),
                    None,
                    chips(
                        "orch-rollback",
                        rollback,
                        &row.rollback,
                        |s, v| s.rollback = v,
                        ix,
                        cx,
                    ),
                ));
            }
        }
        StepType::Loop => {
            let inner = match &row.original {
                Some(Step::Loop(l)) => l.steps.len(),
                _ => 0,
            };
            fields = fields
                .child(field(
                    tr("ui.catalog.step.max_iterations"),
                    None,
                    div().w(px(120.)).child(Input::new(&row.number)),
                ))
                .child(quiet_line(trf(
                    "ui.catalog.step.loop_yaml",
                    &[("count", inner.to_string())],
                )));
        }
        StepType::Action => {
            let actions = draft::ACTIONS
                .iter()
                .map(|a| (*a, tr(draft::action_key(*a))))
                .collect();
            fields = fields.child(field(
                tr("ui.catalog.step.action"),
                None,
                chips(
                    "orch-action",
                    actions,
                    &row.action,
                    |s, v| s.action = v,
                    ix,
                    cx,
                ),
            ));
            if row.action == ActionKind::RunCommand {
                fields = fields.child(field(
                    tr("ui.catalog.step.command"),
                    None,
                    Input::new(&row.command),
                ));
            }
            if matches!(
                row.action,
                ActionKind::GitPush | ActionKind::CreatePr | ActionKind::WaitCi
            ) {
                fields = fields.child(field(
                    tr("ui.catalog.step.repo"),
                    Some(tr("ui.catalog.step.repo_hint")),
                    Input::new(&row.repo),
                ));
            }
        }
        StepType::Orchestration => {
            let list: Vec<String> = orchestrations
                .iter()
                .filter(|o| *o != name)
                .cloned()
                .collect();
            fields = fields.child(field(
                tr("ui.catalog.step.use"),
                Some(tr("ui.catalog.step.use_hint")),
                chips(
                    "orch-use",
                    names_with(&list, &row.target),
                    &row.target,
                    |s, v| s.target = v,
                    ix,
                    cx,
                ),
            ));
        }
    }
    let on_error = vec![
        (ErrorChoice::AskHuman, tr("ui.catalog.step.error_ask")),
        (ErrorChoice::Retry, tr("ui.catalog.step.error_retry")),
        (ErrorChoice::Goto, tr("ui.catalog.step.error_goto")),
    ];
    let mut error_control = div().flex().items_center().gap_3().child(chips(
        "orch-error",
        on_error,
        &row.on_error,
        |s, v| s.on_error = v,
        ix,
        cx,
    ));
    if row.on_error != ErrorChoice::AskHuman {
        error_control =
            error_control.child(div().w(px(160.)).child(Input::new(&row.on_error_value)));
    }
    fields.child(field(
        tr("ui.catalog.step.on_error"),
        Some(tr(match row.on_error {
            ErrorChoice::AskHuman => "ui.catalog.step.error_ask_hint",
            ErrorChoice::Retry => "ui.catalog.step.error_retry_hint",
            ErrorChoice::Goto => "ui.catalog.step.error_goto_hint",
        })),
        error_control,
    ))
}

fn new_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let taken = taken(shell);
    let project = shell.project.clone();
    let agents = shell.orchestrations.agents.clone();
    let open_name = shell
        .orchestrations
        .doc
        .as_ref()
        .map(|d| d.doc.name.clone());
    let Some(dialog) = shell.orchestrations.new.as_ref() else {
        return div().into_any_element();
    };
    let typed = !dialog.name_value(cx).is_empty();
    let problem = if typed {
        dialog.name_problem(&taken, cx)
    } else {
        None
    }
    .or_else(|| dialog.error.clone());

    let mut sources = div().flex().flex_col().gap_1p5();
    for template in ORCHESTRATION_TEMPLATES {
        let (label, hint) = template_keys(template);
        let source = NewSource::Template((*template).to_owned());
        sources = sources.child(source_choice(
            SharedString::from(format!("orch-new-{template}")),
            tr(label),
            tr(hint),
            dialog.source == source,
            source,
            new_dialog_of,
            cx,
        ));
    }
    let copy_target = match &dialog.source {
        NewSource::Copy(name) => Some(name.clone()),
        NewSource::Template(_) => open_name,
    };
    if let Some(from) = copy_target {
        let source = NewSource::Copy(from.clone());
        sources = sources.child(source_choice(
            "orch-new-copy",
            trf("ui.catalog.new.copy_of", &[("name", from)]),
            tr("ui.catalog.new.copy_hint"),
            dialog.source == source,
            source,
            new_dialog_of,
            cx,
        ));
    }

    let mut agent_row = div().flex().flex_wrap().gap_1p5();
    for (n, agent) in agents.iter().enumerate() {
        let value = agent.clone();
        agent_row = agent_row.child(
            pick(
                SharedString::from(format!("orch-new-agent-{n}")),
                agent.clone(),
                dialog.agent.as_ref() == Some(agent),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.orchestrations.new.as_mut() {
                    d.agent = Some(value.clone());
                }
                cx.notify();
            })),
        );
    }

    let mut locations = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "orch-new-root",
            tr("ui.catalog.location.root"),
            dialog.location.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.orchestrations.new.as_mut() {
                d.location = None;
            }
            cx.notify();
        })),
    );
    if let Some(project) = project {
        let selected = dialog.location.as_ref() == Some(&project);
        locations = locations.child(
            pick("orch-new-project", location_label(Some(&project)), selected).on_click(
                cx.listener(move |this, _, _, cx| {
                    if let Some(d) = this.orchestrations.new.as_mut() {
                        d.location = Some(project.clone());
                    }
                    cx.notify();
                }),
            ),
        );
    }

    let can_create = problem.is_none() && !dialog.busy;
    let create_btn = button(
        "orch-new-create",
        if dialog.busy {
            tr("ui.catalog.new.creating")
        } else {
            tr("ui.catalog.new.create")
        },
        BtnKind::Primary,
    );
    let create_btn = if can_create {
        create_btn.on_click(cx.listener(|this, _, window, cx| create(this, window, cx)))
    } else {
        disabled(create_btn)
    };
    let name_field = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(name_input(dialog, problem.as_ref()))
        .child(match &problem {
            Some(problem) => field_error(problem.clone()),
            None => div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.new.name_hint")),
        });
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(dialog_header(
            "orch-new-close",
            tr("ui.catalog.orch.new"),
            dialog.busy,
            |this| this.orchestrations.new = None,
            cx,
        ))
        .child(field(tr("ui.catalog.new.name"), None, name_field))
        .child(field(tr("ui.catalog.new.source"), None, sources));
    if matches!(dialog.source, NewSource::Template(_)) && !agents.is_empty() {
        panel = panel.child(field(
            tr("ui.catalog.new.agent"),
            Some(tr("ui.catalog.new.agent_hint")),
            agent_row,
        ));
    }
    let panel = panel
        .child(field(tr("ui.catalog.new.location"), None, locations))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "orch-new-cancel",
                        tr("ui.common.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.orchestrations.new = None;
                        cx.notify();
                    })),
                )
                .child(create_btn),
        );
    super::catalog_kit::dialog("orch-new-dialog", 560., panel)
}

fn delete_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(d) = shell.orchestrations.delete.as_ref() else {
        return div().into_any_element();
    };
    let force = !d.used_by.is_empty();
    let body = delete_body(
        d,
        "ui.catalog.orch.delete_title",
        |this| this.orchestrations.delete = None,
        |this, _, cx| {
            if let Some(d) = this.orchestrations.delete.as_mut() {
                d.acknowledged = !d.acknowledged;
            }
            cx.notify();
        },
        cx,
    );
    let label = match (d.busy, force) {
        (true, _) => tr("ui.catalog.delete.deleting"),
        (false, true) => tr("ui.catalog.delete.force"),
        (false, false) => tr("ui.catalog.delete.confirm"),
    };
    let confirm = button("orch-delete-confirm", label, BtnKind::Danger);
    let confirm = if d.busy || (force && !d.acknowledged) {
        disabled(confirm)
    } else {
        confirm.on_click(cx.listener(|this, _, window, cx| confirm_delete(this, window, cx)))
    };
    let panel = body.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .pt_2()
            .child(
                button(
                    "orch-delete-cancel",
                    tr("ui.catalog.delete.keep"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.orchestrations.delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    dialog("orch-delete-dialog", 520., panel)
}

/// Esc: closes the "new" or "delete" dialog, unless it is working. `true` when one closed.
pub fn close_dialog(shell: &mut Shell) -> bool {
    let st = &mut shell.orchestrations;
    if st.delete.as_ref().is_some_and(|d| !d.busy) {
        st.delete = None;
        return true;
    }
    if st.new.as_ref().is_some_and(|d| !d.busy) {
        st.new = None;
        return true;
    }
    false
}
