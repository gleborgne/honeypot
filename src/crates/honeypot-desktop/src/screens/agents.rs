//! Agents: the list of the agent definitions seen from the project filter, and an editor for
//! one of them. The editor shows one file in two views, a form and the raw YAML, over one
//! draft: one Save, one unsaved-changes guard, one conflict flow (see `catalog_draft`).
//! New agents come from a template or a copy; names never change (copy, then delete).

use std::time::Duration;

use gpui_kit::component::input::{Editor, Input, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_config::model::{AgentDef, Effort, PermissionPolicy};
use honeypot_core::{HarnessKind, ProjectId};

use super::catalog_kit::*;
use crate::app::Shell;
use honeypot_client::Scope;
use honeypot_client::config::{
    AGENT_TEMPLATES, AgentFile, DeleteOutcome, NewAgentSource, PERMISSION_CATEGORIES, WriteOutcome,
};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};
use honeypot_view::viewmodel::TagKind;

#[derive(Default)]
pub struct AgentsState {
    list: Vec<AgentDetail>,
    /// The project filter the list was read for.
    seen_from: Option<Option<ProjectId>>,
    doc: Option<AgentDoc>,
    /// A file is being read.
    opening: bool,
    pending: Option<Pending>,
    new: Option<NewDialog>,
    delete: Option<DeleteDialog>,
    health: Vec<HarnessHealth>,
    health_asked: bool,
    /// Demo state of `--screen` (mock), applied once.
    demo: Option<String>,
    demo_taken: bool,
}

struct AgentDoc {
    doc: Doc,
    /// `None` while the text does not read as an agent: only the YAML view works.
    form: Option<AgentForm>,
    /// Fields the harness ignores (from the catalog).
    unsupported: Vec<String>,
}

/// The form view of one agent. `base` is the definition it was filled from: the fields the
/// form does not show (MCP servers, learned permissions) travel in it untouched.
struct AgentForm {
    base: AgentDef,
    harness: HarnessKind,
    effort: Option<Effort>,
    user_settings: bool,
    fallback: Option<String>,
    /// One per [`PERMISSION_CATEGORIES`]: the choice and its patterns.
    permissions: Vec<(PermissionChoice, Entity<InputState>)>,
    model: Entity<InputState>,
    instructions: Entity<TextareaState>,
    skills: Entity<InputState>,
    tools_allow: Entity<InputState>,
    tools_deny: Entity<InputState>,
}

const EFFORTS: [Option<Effort>; 5] = [
    None,
    Some(Effort::Low),
    Some(Effort::Medium),
    Some(Effort::High),
    Some(Effort::Max),
];

fn effort_key(effort: Option<Effort>) -> &'static str {
    match effort {
        None => "ui.catalog.effort.default",
        Some(Effort::Low) => "ui.catalog.effort.low",
        Some(Effort::Medium) => "ui.catalog.effort.medium",
        Some(Effort::High) => "ui.catalog.effort.high",
        Some(Effort::Max) => "ui.catalog.effort.max",
    }
}

fn template_keys(template: &str) -> (&'static str, &'static str) {
    match template {
        "developer" => (
            "ui.catalog.template.developer",
            "ui.catalog.template.developer_hint",
        ),
        "reviewer" => (
            "ui.catalog.template.reviewer",
            "ui.catalog.template.reviewer_hint",
        ),
        _ => (
            "ui.catalog.template.blank",
            "ui.catalog.template.blank_hint",
        ),
    }
}

impl AgentForm {
    fn new(def: AgentDef, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let permissions = PERMISSION_CATEGORIES
            .iter()
            .map(|category| {
                let (choice, patterns) =
                    PermissionChoice::of(draft::policy_rule(&def.permissions, category));
                let input = text_input(
                    &draft::join_list(&patterns),
                    tr("ui.catalog.agent.patterns_placeholder"),
                    window,
                    cx,
                );
                (choice, input)
            })
            .collect();
        let instructions_text = def.instructions.clone().unwrap_or_default();
        let instructions = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(5, 18)
                .placeholder(tr("ui.catalog.agent.instructions_placeholder"));
            state.set_value(instructions_text, window, cx);
            state
        });
        cx.subscribe_in(
            &instructions,
            window,
            |_: &mut Shell, _, event: &gpui_kit::component::input::InputEvent, _, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        let model = text_input(
            def.model.as_deref().unwrap_or_default(),
            tr("ui.catalog.agent.model_placeholder"),
            window,
            cx,
        );
        let skills = text_input(
            &draft::join_list(&def.skills),
            tr("ui.catalog.agent.list_placeholder"),
            window,
            cx,
        );
        let tools_allow = text_input(
            &draft::join_list(def.tools.allow.as_deref().unwrap_or_default()),
            tr("ui.catalog.agent.tools_allow_placeholder"),
            window,
            cx,
        );
        let tools_deny = text_input(
            &draft::join_list(def.tools.deny.as_deref().unwrap_or_default()),
            tr("ui.catalog.agent.list_placeholder"),
            window,
            cx,
        );
        Self {
            harness: def.harness,
            effort: def.effort,
            user_settings: def.user_settings,
            fallback: def.fallback.clone(),
            permissions,
            model,
            instructions,
            skills,
            tools_allow,
            tools_deny,
            base: def,
        }
    }

    /// The definition the form describes.
    fn def(&self, cx: &App) -> AgentDef {
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let mut def = self.base.clone();
        def.harness = self.harness;
        def.effort = self.effort;
        def.user_settings = self.user_settings;
        def.fallback = self.fallback.clone();
        let model = value(&self.model);
        def.model = (!model.trim().is_empty()).then(|| model.trim().to_owned());
        let instructions = self.instructions.read(cx).value().to_string();
        def.instructions = (!instructions.trim().is_empty()).then_some(instructions);
        def.skills = draft::split_list(&value(&self.skills));
        // An empty field: as in the file when it said "none" (an empty list), else unset.
        let list = |text: String, base: &Option<Vec<String>>| {
            let items = draft::split_list(&text);
            if items.is_empty() {
                base.as_ref().filter(|b| b.is_empty()).cloned()
            } else {
                Some(items)
            }
        };
        def.tools.allow = list(value(&self.tools_allow), &self.base.tools.allow);
        def.tools.deny = list(value(&self.tools_deny), &self.base.tools.deny);
        let mut policy = PermissionPolicy::default();
        for (category, (choice, patterns)) in PERMISSION_CATEGORIES.iter().zip(&self.permissions) {
            let rule = choice.rule(draft::split_list(&value(patterns)));
            draft::set_policy_rule(&mut policy, category, rule);
        }
        def.permissions = policy;
        def
    }

    /// Fields the form cannot save as they are: `(category, message)`.
    fn errors(&self, cx: &App) -> Vec<(&'static str, SharedString)> {
        let mut errors = Vec::new();
        for (category, (choice, patterns)) in PERMISSION_CATEGORIES.iter().zip(&self.permissions) {
            if *choice == PermissionChoice::Patterns
                && draft::split_list(&patterns.read(cx).value()).is_empty()
            {
                errors.push((*category, tr("ui.catalog.agent.patterns_required")));
            }
        }
        errors
    }
}

impl AgentDoc {
    fn dirty(&self, cx: &App) -> bool {
        let text_changed = self.doc.text(cx) != self.doc.base_text;
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => text_changed || form.def(cx) != form.base,
            _ => text_changed,
        }
    }
}

fn source_of(item: AgentFile) -> DocSource {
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

// ---------------------------------------------------------------- loading and opening

/// Reads the agents visible from the project filter; opens the first one when none is open.
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let project = shell.project.clone();
    let result = shell.store.client.agents(project.as_ref());
    let st = &mut shell.agents;
    if let Some(list) = shell.store.keep(result) {
        st.list = list;
    }
    if !st.demo_taken {
        st.demo_taken = true;
        st.demo = take_demo("agents");
    }
    if st.seen_from.as_ref() != Some(&project) {
        st.seen_from = Some(project);
        // Another project: a file without changes gives way to the new list.
        let clean = st.doc.as_ref().is_none_or(|d| !d.dirty(cx));
        if clean {
            st.doc = None;
        }
    }
    if !st.health_asked {
        st.health_asked = true;
        call_soft(
            shell,
            window,
            cx,
            |client| client.harness_health(),
            |shell, health, _, cx| {
                shell.agents.health = health.unwrap_or_default();
                cx.notify();
            },
        );
    }
    let st = &shell.agents;
    if st.doc.is_none() && !st.opening && st.new.is_none() {
        let wanted = match st.demo.as_deref() {
            Some("agents-long") => st
                .list
                .iter()
                .find(|a| a.name.len() > 30)
                .map(|a| a.name.clone()),
            _ => None,
        };
        if let Some(name) = wanted.or_else(|| st.list.first().map(|a| a.name.clone())) {
            open(shell, name, window, cx);
        } else if matches!(st.demo.as_deref(), Some("agents-new" | "agents-name-error")) {
            apply_demo(shell, window, cx);
        }
    }
}

fn open(shell: &mut Shell, name: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.agents.opening = true;
    let project = shell.project.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.agent_file(&name, project.as_ref()),
        |shell, item, window, cx| {
            shell.agents.opening = false;
            let Some(item) = item else { return };
            let unsupported = shell
                .agents
                .list
                .iter()
                .find(|a| a.name == item.name)
                .map(|a| a.unsupported.clone())
                .unwrap_or_default();
            let mut doc = Doc::new(source_of(item), yaml_changed, window, cx);
            let form = match draft::parse_agent(&doc.base_text) {
                Ok(def) => Some(AgentForm::new(def, window, cx)),
                Err(problem) => {
                    doc.view = ViewMode::Yaml;
                    doc.problems = vec![Problem::local(&problem)];
                    None
                }
            };
            shell.agents.doc = Some(AgentDoc {
                doc,
                form,
                unsupported,
            });
            apply_demo(shell, window, cx);
            cx.notify();
        },
    );
}

/// Asks to open another file: behind the guard when the open one has changes.
fn request(shell: &mut Shell, next: Pending, window: &mut Window, cx: &mut Context<Shell>) {
    let dirty = shell.agents.doc.as_ref().is_some_and(|d| d.dirty(cx));
    if dirty {
        shell.agents.pending = Some(next);
        cx.notify();
    } else {
        go_on(shell, next, window, cx);
    }
}

fn go_on(shell: &mut Shell, next: Pending, window: &mut Window, cx: &mut Context<Shell>) {
    shell.agents.pending = None;
    match next {
        Pending::Open(name) => {
            shell.agents.doc = None;
            open(shell, name, window, cx);
        }
        Pending::Discard => discard(shell, window, cx),
        Pending::New => open_new(shell, None, window, cx),
    }
    cx.notify();
}

/// Back to the file as read.
fn discard(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    let text = d.doc.base_text.clone();
    d.doc.set_text(text.clone(), window, cx);
    d.doc.problems.clear();
    d.doc.generation += 1;
    match draft::parse_agent(&text) {
        Ok(def) => d.form = Some(AgentForm::new(def, window, cx)),
        Err(problem) => {
            d.form = None;
            d.doc.view = ViewMode::Yaml;
            d.doc.problems = vec![Problem::local(&problem)];
        }
    }
    cx.notify();
}

// ---------------------------------------------------------------- the two views

fn yaml_changed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    d.doc.saved = false;
    d.doc.generation += 1;
    let generation = d.doc.generation;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(300))
            .await;
        let _ = this.update_in(cx, |shell, _, cx| check_yaml(shell, generation, cx));
    })
    .detach();
    cx.notify();
}

/// Problems of the YAML view's text (the app's own parser: there is no agent check endpoint).
fn check_yaml(shell: &mut Shell, generation: u64, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    if d.doc.generation != generation {
        return;
    }
    let text = d.doc.text(cx);
    d.doc.problems = match draft::parse_agent(&text) {
        Err(problem) => vec![Problem::local(&problem)],
        Ok(def) if def.name != d.doc.name => vec![name_problem(&d.doc.name, &text)],
        Ok(_) => Vec::new(),
    };
    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
    cx.notify();
}

/// "The name cannot change", on the `name:` line.
pub(super) fn name_problem(name: &str, text: &str) -> Problem {
    let line = text
        .lines()
        .position(|l| l.starts_with("name:"))
        .and_then(|i| u32::try_from(i + 1).ok());
    Problem {
        message: trf("ui.catalog.name_fixed", &[("name", name.to_owned())]).to_string(),
        line,
        column: Some(1),
        warning: false,
    }
}

fn switch_view(shell: &mut Shell, view: ViewMode, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    if d.doc.view == view {
        return;
    }
    match view {
        ViewMode::Yaml => {
            // The form's changes written onto the text: the keys it did not touch keep theirs.
            if let Some(form) = &d.form {
                let def = form.def(cx);
                if def != form.base {
                    let text = draft::render(&d.doc.text(cx), &def);
                    d.doc.set_text(text, window, cx);
                }
            }
            d.doc.view = ViewMode::Yaml;
            let generation = d.doc.generation;
            check_yaml(shell, generation, cx);
        }
        ViewMode::Form => {
            let text = d.doc.text(cx);
            match draft::parse_agent(&text) {
                // The form cannot show this text: stay on the YAML view and say why.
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
                        d.form = Some(AgentForm::new(def, window, cx));
                    }
                    d.doc.problems.clear();
                    d.doc.view = ViewMode::Form;
                }
            }
        }
    }
    cx.notify();
}

// ---------------------------------------------------------------- save

fn save(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    let def = match (&d.doc.view, &d.form) {
        (ViewMode::Form, Some(form)) => {
            if !form.errors(cx).is_empty() {
                return;
            }
            form.def(cx)
        }
        _ => {
            let text = d.doc.text(cx);
            match draft::parse_agent(&text) {
                Err(problem) => {
                    d.doc.problems = vec![Problem::local(&problem)];
                    show_squiggles(&d.doc.yaml, &d.doc.problems, cx);
                    cx.notify();
                    return;
                }
                Ok(def) => def,
            }
        }
    };
    if def.name != d.doc.name {
        let text = d.doc.text(cx);
        d.doc.problems = vec![name_problem(&d.doc.name, &text)];
        cx.notify();
        return;
    }
    d.doc.saving = true;
    d.doc.conflict = None;
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    let hash = d.doc.hash.clone();
    let definition = draft::agent_to_draft(&def);
    call_soft(
        shell,
        window,
        cx,
        move |client| client.save_agent(&name, location.as_ref(), &hash, &definition),
        saved,
    );
    cx.notify();
}

fn saved(
    shell: &mut Shell,
    outcome: Option<WriteOutcome<honeypot_client::config::Saved>>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(d) = shell.agents.doc.as_mut() else {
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
            reread(shell, window, cx);
        }
    }
    cx.notify();
}

/// Reads the open file again: it becomes the base of both views.
fn reread(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_ref() else {
        return;
    };
    let name = d.doc.name.clone();
    let location = d.doc.location.clone();
    call_soft(
        shell,
        window,
        cx,
        move |client| client.agent_file(&name, location.as_ref()),
        |shell, item, window, cx| {
            let Some(item) = item else { return };
            let Some(d) = shell.agents.doc.as_mut() else {
                return;
            };
            let saved = d.doc.saved;
            d.doc.reset(source_of(item), window, cx);
            d.doc.saved = saved;
            match draft::parse_agent(&d.doc.base_text) {
                Ok(def) => d.form = Some(AgentForm::new(def, window, cx)),
                Err(problem) => {
                    d.form = None;
                    d.doc.view = ViewMode::Yaml;
                    d.doc.problems = vec![Problem::local(&problem)];
                }
            }
            cx.notify();
        },
    );
}

/// "Overwrite": saves again over the file as it is now (or writes it again when it is gone).
fn overwrite(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(d) = shell.agents.doc.as_mut() else {
        return;
    };
    match d.doc.conflict.take() {
        Some(Some(current)) => {
            d.doc.hash = current;
            save(shell, window, cx);
        }
        Some(None) => {
            let def = match (&d.doc.view, &d.form) {
                (ViewMode::Form, Some(form)) => Some(form.def(cx)),
                _ => draft::parse_agent(&d.doc.text(cx)).ok(),
            };
            let Some(def) = def else { return };
            d.doc.saving = true;
            let location = d.doc.location.clone();
            let source = NewAgentSource::Definition(draft::agent_to_draft(&def));
            call_soft(
                shell,
                window,
                cx,
                move |client| client.create_agent(location.as_ref(), &source),
                saved,
            );
        }
        None => {}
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
        None => NewSource::Template("blank".into()),
    };
    // A copy goes next to its original; a new file where the filter points.
    let location = match &copy_of {
        Some(_) => shell
            .agents
            .doc
            .as_ref()
            .and_then(|d| d.doc.location.clone()),
        None => shell.project.clone(),
    };
    let dialog = NewDialog::new(
        source,
        location,
        tr("ui.catalog.new.name_placeholder"),
        window,
        cx,
    );
    if let Some(name) = copy_of {
        let suggestion = format!("{name}-2");
        dialog
            .name
            .update(cx, |s, cx| s.set_value(suggestion, window, cx));
    }
    shell.agents.new = Some(dialog);
    cx.notify();
}

/// Names already taken, with where they live.
fn taken(shell: &Shell) -> Vec<(Option<ProjectId>, String)> {
    shell
        .agents
        .list
        .iter()
        .map(|a| {
            let location = match a.scope {
                Scope::Global => None,
                Scope::Project => shell.project.clone(),
            };
            (location, a.name.clone())
        })
        .collect()
}

fn create(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let taken = taken(shell);
    let from_project = shell
        .agents
        .doc
        .as_ref()
        .and_then(|d| d.doc.location.clone());
    let Some(dialog) = shell.agents.new.as_mut() else {
        return;
    };
    if let Some(problem) = dialog.name_problem(&taken, cx) {
        dialog.error = Some(problem);
        cx.notify();
        return;
    }
    let name = dialog.name_value(cx);
    let source = match &dialog.source {
        NewSource::Template(template) => NewAgentSource::Template {
            template: template.clone(),
            name: name.clone(),
        },
        NewSource::Copy(from) => NewAgentSource::Duplicate {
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
        move |client| client.create_agent(location.as_ref(), &source),
        move |shell, outcome, window, cx| {
            let Some(dialog) = shell.agents.new.as_mut() else {
                return;
            };
            dialog.busy = false;
            match outcome {
                None => {}
                Some(WriteOutcome::Saved(_)) => {
                    shell.agents.new = None;
                    shell.agents.doc = None;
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
    let Some(d) = shell.agents.doc.as_ref() else {
        return;
    };
    shell.agents.delete = Some(DeleteDialog {
        name: d.doc.name.clone(),
        location: d.doc.location.clone(),
        used_by: d.doc.used_by.clone(),
        acknowledged: false,
        busy: false,
    });
    cx.notify();
}

fn confirm_delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.agents.delete.as_mut() else {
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
        move |client| client.delete_agent(&name, location.as_ref(), force),
        |shell, outcome, _, cx| {
            match outcome {
                None => {
                    if let Some(dialog) = shell.agents.delete.as_mut() {
                        dialog.busy = false;
                    }
                }
                Some(DeleteOutcome::Deleted) => {
                    shell.agents.delete = None;
                    shell.agents.doc = None;
                }
                // Something started using it meanwhile: show the new list, ask again.
                Some(DeleteOutcome::InUse(used_by)) => {
                    if let Some(dialog) = shell.agents.delete.as_mut() {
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
    let Some(demo) = shell.agents.demo.take() else {
        return;
    };
    match demo.as_str() {
        "agents-yaml" => switch_view(shell, ViewMode::Yaml, window, cx),
        "agents-invalid" => {
            switch_view(shell, ViewMode::Yaml, window, cx);
            if let Some(d) = shell.agents.doc.as_mut() {
                let text = d.doc.text(cx).replacen("model:", "modle:", 1);
                d.doc.set_text(text, window, cx);
                let generation = d.doc.generation;
                check_yaml(shell, generation, cx);
            }
        }
        "agents-form-error" => {
            if let Some(form) = shell.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                form.permissions[2].0 = PermissionChoice::Patterns;
                form.model
                    .update(cx, |s, cx| s.set_value("sonnet", window, cx));
            }
        }
        "agents-new" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.agents.new.as_mut() {
                dialog.source = NewSource::Template("developer".into());
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("dev-frontend", window, cx));
            }
        }
        "agents-name-error" => {
            open_new(shell, None, window, cx);
            if let Some(dialog) = shell.agents.new.as_mut() {
                dialog
                    .name
                    .update(cx, |s, cx| s.set_value("Mon Agent!", window, cx));
            }
        }
        "agents-delete" => ask_delete(shell, cx),
        "agents-conflict" => {
            if let Some(d) = shell.agents.doc.as_mut() {
                if let Some(form) = d.form.as_ref() {
                    form.model
                        .update(cx, |s, cx| s.set_value("sonnet", window, cx));
                }
                d.doc.hash = "changed-elsewhere".into();
            }
            save(shell, window, cx);
        }
        "agents-guard" => {
            if let Some(form) = shell.agents.doc.as_ref().and_then(|d| d.form.as_ref()) {
                form.model
                    .update(cx, |s, cx| s.set_value("sonnet", window, cx));
            }
            shell.agents.pending = Some(Pending::Open("reviewer".into()));
        }
        _ => {}
    }
}

// ---------------------------------------------------------------- render

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let dirty = shell.agents.doc.as_ref().is_some_and(|d| d.dirty(cx));
    let open_name = shell.agents.doc.as_ref().map(|d| d.doc.name.clone());
    let mut rows = Vec::new();
    for (ix, agent) in shell.agents.list.iter().enumerate() {
        let selected = open_name.as_deref() == Some(agent.name.as_str());
        let subtitle = match &agent.model {
            Some(model) => format!("{} · {model}", harness_label(&agent.harness)),
            None => harness_label(&agent.harness).to_string(),
        };
        let mut tags = Vec::new();
        if agent.scope == Scope::Project {
            tags.push(tag(tr("ui.scope.project"), TagKind::Info));
        }
        if !agent.diagnostics.is_empty() {
            tags.push(tag(tr("ui.orch.invalid"), TagKind::Bad));
        }
        let name = agent.name.clone();
        rows.push(
            list_row(
                SharedString::from(format!("agent-{ix}")),
                agent.name.clone(),
                subtitle,
                tags,
                selected,
                selected && dirty,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.agents.doc.as_ref().map(|d| &d.doc.name) != Some(&name) {
                    request(this, Pending::Open(name.clone()), window, cx);
                }
            }))
            .into_any_element(),
        );
    }
    let empty = shell.agents.list.is_empty().then(|| {
        div()
            .px_2()
            .py_3()
            .child(muted(tr("ui.agents.empty")))
            .into_any_element()
    });
    let list = list_column(
        "agents-list",
        trn("ui.agents.count", shell.agents.list.len()),
        tr("ui.catalog.agent.new"),
        |this, window, cx| request(this, Pending::New, window, cx),
        rows,
        empty,
        cx,
    );
    let body = match shell.agents.doc.is_some() {
        true => detail(shell, dirty, cx),
        false => page_scroller("agent-page", empty_page(shell, cx)),
    };
    // A calm line above the page when an agent's harness is not installed.
    let used: Vec<&str> = shell
        .agents
        .list
        .iter()
        .map(|a| a.harness.as_str())
        .collect();
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .children(
            crate::screens::onboarding::harness_notice(&used)
                .map(|n| div().flex_none().px_6().pt_4().child(n)),
        )
        .child(div().flex_1().min_h_0().flex().child(body));
    let mut root = div().relative().size_full().flex().child(list).child(body);
    if shell.agents.new.is_some() {
        root = root.child(new_dialog(shell, cx));
    }
    if shell.agents.delete.is_some() {
        root = root.child(delete_dialog(shell, cx));
    }
    root.into_any_element()
}

/// No file open: nothing in the list yet, or a file being read.
fn empty_page(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let page = div().w_full().max_w(px(640.)).p_6().pt(px(80.));
    if shell.agents.opening || !shell.agents.list.is_empty() {
        return page.child(muted(tr("ui.catalog.loading")));
    }
    page.child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_center()
            .child(icon_colored(AppIcon::Agent, ICON_EMPTY, theme::TEXT_SUBTLE))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.catalog.agent.empty_title")),
            )
            .child(muted(tr("ui.catalog.agent.empty_body")))
            .child(
                button(
                    "agents-empty-new",
                    tr("ui.catalog.agent.new"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| open_new(this, None, window, cx))),
            ),
    )
}

fn detail(shell: &mut Shell, dirty: bool, cx: &mut Context<Shell>) -> AnyElement {
    let health = shell.agents.health.clone();
    let pending = shell.agents.pending.clone();
    let fallbacks: Vec<String> = shell.agents.list.iter().map(|a| a.name.clone()).collect();
    let Some(d) = shell.agents.doc.as_ref() else {
        return div().into_any_element();
    };
    let doc = &d.doc;
    let form_errors = d.form.as_ref().map(|f| f.errors(cx)).unwrap_or_default();
    let blocked = match doc.view {
        ViewMode::Form => !form_errors.is_empty(),
        ViewMode::Yaml => doc.problems.iter().any(|p| !p.warning),
    };
    let (save_btn, usable) = save_button("agent-save", dirty, doc.saving, blocked);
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
        .child(
            icon_button(
                "agent-duplicate",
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
                "agent-open-editor",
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
                "agent-delete",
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
                "agent-discard",
                AppIcon::Rollback,
                tr("ui.catalog.discard"),
                IconBtnKind::Ghost,
            )
            .on_click(
                cx.listener(|this, _, window, cx| request(this, Pending::Discard, window, cx)),
            )
        } else {
            icon_button_disabled("agent-discard", AppIcon::Rollback, tr("ui.catalog.discard"))
        })
        .child(save_btn);

    let mut meta = doc_meta(doc);
    if let Some(form) = &d.form {
        let harness = form.harness.to_string();
        meta = meta.child(
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(harness_label(&harness)),
        );
        if let Some(model) = form.base.model.clone() {
            meta = meta.child(div().child(model));
        }
        meta = meta.children(harness_health_tag(&harness, &health));
    }

    let head = editor_head(
        icon_badge(AppIcon::Agent, theme::RUNNING_BG, theme::RUNNING_TEXT),
        doc.name.clone(),
        meta,
        used_by_row("ui.catalog.used_by.label", &doc.used_by, &doc.tasks),
        actions,
        save_bar,
        960.,
    );
    let mut page = div()
        .w_full()
        .max_w(px(960.))
        .flex()
        .flex_col()
        .gap_4()
        .p_6();

    if let Some(pending) = &pending {
        page = page.child(pending_banner(
            &doc.name,
            pending,
            |this, window, cx| {
                if let Some(next) = this.agents.pending.take() {
                    if next == Pending::Discard {
                        discard(this, window, cx);
                    } else {
                        if let Pending::Open(_) = next {
                            // Dropped: the list will show the file as it is on disk.
                        }
                        go_on(this, next, window, cx);
                    }
                }
            },
            |this, _, cx| {
                this.agents.pending = None;
                cx.notify();
            },
            cx,
        ));
    }
    if let Some(conflict) = &doc.conflict {
        page = page.child(conflict_banner(
            conflict.is_none(),
            |this, window, cx| {
                if let Some(d) = this.agents.doc.as_mut() {
                    d.doc.conflict = None;
                    d.doc.saved = false;
                }
                reread(this, window, cx);
            },
            overwrite,
            cx,
        ));
    }

    page = page.child(view_switch("agent-view", doc.view, cx, switch_view));

    match doc.view {
        ViewMode::Form => {
            if let Some(form) = &d.form {
                page = page.children(form_notes(d, &doc.base_text));
                page = page.child(form_view(form, &doc.name, &fallbacks, &form_errors, cx));
            }
        }
        ViewMode::Yaml => {
            if d.form.is_none() {
                page = page.child(quiet_line(tr("ui.catalog.form_unavailable")));
            }
            page = page.child(
                div()
                    .rounded(theme::radius())
                    .overflow_hidden()
                    .child(Editor::new(&doc.yaml).h(px(460.)).bordered(true)),
            );
            if !doc.problems.is_empty() {
                page = page.child(problem_list(
                    "agent-problem",
                    &doc.problems,
                    |this, line, column, window, cx| {
                        if let Some(d) = this.agents.doc.as_mut() {
                            d.doc.go_to(line, column, window, cx);
                        }
                        cx.notify();
                    },
                    cx,
                ));
            } else {
                page = page.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::SUCCESS_TEXT))
                        .child(icon(AppIcon::CircleCheck, ICON_SMALL))
                        .child(tr("ui.catalog.yaml_ok")),
                );
            }
        }
    }
    editor_frame("agent-page", head, page)
}

/// Quiet lines over the form: what it cannot show, what a save from it does to comments.
fn form_notes(d: &AgentDoc, base_text: &str) -> Vec<Div> {
    let mut notes = Vec::new();
    if let Some(form) = &d.form
        && (!form.base.mcp_servers.is_empty() || !form.base.learned_permissions.is_empty())
    {
        notes.push(quiet_line(tr("ui.catalog.agent.yaml_only")));
    }
    // Agents are saved field by field: the service writes the file again.
    if draft::has_comments(base_text) {
        notes.push(quiet_line(tr("ui.catalog.agent.comments_lost")));
    }
    if !d.unsupported.is_empty() {
        notes.push(quiet_line(trf(
            "ui.agents.unsupported",
            &[("fields", d.unsupported.join(", "))],
        )));
    }
    notes
}

fn form_view(
    form: &AgentForm,
    name: &str,
    agents: &[String],
    errors: &[(&'static str, SharedString)],
    cx: &mut Context<Shell>,
) -> Div {
    // Harness, model, effort.
    let mut harnesses = div().flex().flex_wrap().gap_1p5();
    let mut offered: Vec<HarnessKind> = draft::HARNESSES.to_vec();
    if !offered.contains(&form.harness) {
        offered.push(form.harness);
    }
    for harness in offered {
        harnesses = harnesses.child(
            pick(
                SharedString::from(format!("agent-harness-{harness}")),
                harness_label(&harness.to_string()),
                form.harness == harness,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.harness = harness;
                }
                cx.notify();
            })),
        );
    }
    let mut efforts = div().flex().flex_wrap().gap_1p5();
    for (ix, effort) in EFFORTS.into_iter().enumerate() {
        efforts = efforts.child(
            pick(
                SharedString::from(format!("agent-effort-{ix}")),
                tr(effort_key(effort)),
                form.effort == effort,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.effort = effort;
                }
                cx.notify();
            })),
        );
    }
    let engine = form_section(
        tr("ui.catalog.agent.section_engine"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(tr("ui.agents.harness"), None, harnesses))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().child(field(
                        tr("ui.agents.model"),
                        Some(tr("ui.catalog.agent.model_hint")),
                        Input::new(&form.model),
                    )))
                    .child(div().flex_1().child(field(
                        tr("ui.agents.effort"),
                        Some(tr("ui.catalog.agent.effort_hint")),
                        efforts,
                    ))),
            ),
    );

    let instructions = form_section(
        tr("ui.agents.instructions"),
        field(
            tr("ui.catalog.agent.instructions_label"),
            Some(tr("ui.catalog.agent.instructions_hint")),
            Textarea::new(&form.instructions),
        ),
    );

    // Permissions: one row per category.
    let mut rows = div().flex().flex_col().gap_3();
    for (ix, category) in PERMISSION_CATEGORIES.iter().enumerate() {
        let (current, patterns) = &form.permissions[ix];
        let mut choices = div().flex().flex_wrap().gap_1p5();
        for choice in draft::PERMISSION_CHOICES {
            choices = choices.child(
                pick(
                    SharedString::from(format!("agent-perm-{ix}-{}", choice.key())),
                    tr(choice.key()),
                    *current == choice,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                        f.permissions[ix].0 = choice;
                    }
                    cx.notify();
                })),
            );
        }
        let mut control = div().flex().flex_col().gap_1p5().child(choices);
        if *current == PermissionChoice::Patterns {
            control = control.child(Input::new(patterns));
        }
        if let Some((_, error)) = errors.iter().find(|(c, _)| c == category) {
            control = control.child(field_error(error.clone()));
        }
        rows = rows.child(
            div()
                .flex()
                .gap_4()
                .child(
                    div()
                        .w(px(190.))
                        .flex_none()
                        .pt(px(5.))
                        .text_size(px(theme::TEXT_SECONDARY))
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(tr(draft::category_key(category))),
                )
                .child(div().flex_1().min_w_0().child(control)),
        );
    }
    let permissions = form_section(
        tr("ui.agents.permissions"),
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted(tr("ui.catalog.agent.permissions_hint")))
            .child(rows),
    );

    let tools = form_section(
        tr("ui.catalog.agent.section_tools"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(
                tr("ui.agents.skills"),
                Some(tr("ui.catalog.agent.skills_hint")),
                Input::new(&form.skills),
            ))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .child(div().flex_1().child(field(
                        tr("ui.agents.tools_allow"),
                        Some(tr("ui.catalog.agent.tools_allow_hint")),
                        Input::new(&form.tools_allow),
                    )))
                    .child(div().flex_1().child(field(
                        tr("ui.agents.tools_deny"),
                        Some(tr("ui.catalog.agent.tools_deny_hint")),
                        Input::new(&form.tools_deny),
                    ))),
            ),
    );

    // Fallback and personal settings.
    let mut fallback = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "agent-fallback-none",
            tr("ui.catalog.agent.no_fallback"),
            form.fallback.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                f.fallback = None;
            }
            cx.notify();
        })),
    );
    let mut names: Vec<&String> = agents.iter().filter(|n| *n != name).collect();
    names.dedup();
    if let Some(current) = &form.fallback
        && !names.contains(&current)
    {
        names.push(current);
    }
    for (ix, other) in names.into_iter().enumerate() {
        let value = other.clone();
        fallback = fallback.child(
            pick(
                SharedString::from(format!("agent-fallback-{ix}")),
                other.clone(),
                form.fallback.as_ref() == Some(other),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.fallback = Some(value.clone());
                }
                cx.notify();
            })),
        );
    }
    let mut personal = div().flex().gap_1p5();
    for (on, key) in [
        (true, "ui.catalog.agent.user_settings_on"),
        (false, "ui.catalog.agent.user_settings_off"),
    ] {
        personal = personal.child(
            pick(
                SharedString::from(format!("agent-user-settings-{on}")),
                tr(key),
                form.user_settings == on,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.user_settings = on;
                }
                cx.notify();
            })),
        );
    }
    let more = form_section(
        tr("ui.catalog.agent.section_more"),
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field(
                tr("ui.agents.fallback"),
                Some(tr("ui.catalog.agent.fallback_hint")),
                fallback,
            ))
            .child(field(
                tr("ui.agents.user_settings"),
                Some(tr("ui.catalog.agent.user_settings_hint")),
                personal,
            )),
    );

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(engine)
        .child(instructions)
        .child(permissions)
        .child(tools)
        .child(more)
}

fn new_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let taken = taken(shell);
    let project = shell.project.clone();
    let open_name = shell.agents.doc.as_ref().map(|d| d.doc.name.clone());
    let Some(dialog) = shell.agents.new.as_ref() else {
        return div().into_any_element();
    };
    // The name's problem shows once something is typed, or after "Create".
    let typed = !dialog.name_value(cx).is_empty();
    let problem = if typed {
        dialog.name_problem(&taken, cx)
    } else {
        None
    }
    .or_else(|| dialog.error.clone());

    let mut sources = div().flex().flex_col().gap_1p5();
    for template in AGENT_TEMPLATES {
        let (label, hint) = template_keys(template);
        let selected = dialog.source == NewSource::Template((*template).to_owned());
        sources = sources.child(source_option(
            SharedString::from(format!("agent-new-{template}")),
            tr(label),
            tr(hint),
            selected,
            NewSource::Template((*template).to_owned()),
            cx,
        ));
    }
    let copy_target = match &dialog.source {
        NewSource::Copy(name) => Some(name.clone()),
        NewSource::Template(_) => open_name,
    };
    if let Some(from) = copy_target {
        let selected = dialog.source == NewSource::Copy(from.clone());
        sources = sources.child(source_option(
            "agent-new-copy",
            trf("ui.catalog.new.copy_of", &[("name", from.clone())]),
            tr("ui.catalog.new.copy_hint"),
            selected,
            NewSource::Copy(from),
            cx,
        ));
    }

    let mut locations = div().flex().flex_wrap().gap_1p5().child(
        pick(
            "agent-new-root",
            tr("ui.catalog.location.root"),
            dialog.location.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(d) = this.agents.new.as_mut() {
                d.location = None;
            }
            cx.notify();
        })),
    );
    if let Some(project) = project {
        let selected = dialog.location.as_ref() == Some(&project);
        locations = locations.child(
            pick(
                "agent-new-project",
                location_label(Some(&project)),
                selected,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(d) = this.agents.new.as_mut() {
                    d.location = Some(project.clone());
                }
                cx.notify();
            })),
        );
    }

    let can_create = problem.is_none() && !dialog.busy;
    let create_btn = button(
        "agent-new-create",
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
    let mut name_field = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(name_input(dialog, problem.as_ref()));
    name_field = match &problem {
        Some(problem) => name_field.child(field_error(problem.clone())),
        None => name_field.child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.catalog.new.name_hint")),
        ),
    };
    let panel = div()
        .flex()
        .flex_col()
        .gap_4()
        .child(dialog_header(
            "agent-new-close",
            tr("ui.catalog.agent.new"),
            dialog.busy,
            |this| this.agents.new = None,
            cx,
        ))
        .child(field(tr("ui.catalog.new.name"), None, name_field))
        .child(field(tr("ui.catalog.new.source"), None, sources))
        .child(field(tr("ui.catalog.new.location"), None, locations))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "agent-new-cancel",
                        tr("ui.common.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agents.new = None;
                        cx.notify();
                    })),
                )
                .child(create_btn),
        );
    super::catalog_kit::dialog("agent-new-dialog", 560., panel)
}

fn agent_dialog(shell: &mut Shell) -> Option<&mut NewDialog> {
    shell.agents.new.as_mut()
}

fn source_option(
    id: impl Into<ElementId>,
    title: SharedString,
    hint: SharedString,
    selected: bool,
    source: NewSource,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    source_choice(id, title, hint, selected, source, agent_dialog, cx)
}

/// One way to start a new file: a title and a sentence, picked as a whole.
pub(super) fn source_choice(
    id: impl Into<ElementId>,
    title: SharedString,
    hint: SharedString,
    selected: bool,
    source: NewSource,
    dialog_of: fn(&mut Shell) -> Option<&mut NewDialog>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .border_1()
        .cursor_pointer()
        .role(Role::RadioButton)
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(d) = dialog_of(this) {
                d.source = source.clone();
                d.error = None;
            }
            cx.notify();
        }));
    if selected {
        base.bg(theme::accent_soft()).border_color(c(theme::ACCENT))
    } else {
        base.border_color(c(theme::BORDER_STRONG))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}

fn delete_dialog(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(d) = shell.agents.delete.as_ref() else {
        return div().into_any_element();
    };
    let force = !d.used_by.is_empty();
    let body = delete_body(
        d,
        "ui.catalog.agent.delete_title",
        |this| this.agents.delete = None,
        |this, _, cx| {
            if let Some(d) = this.agents.delete.as_mut() {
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
    let confirm = button("agent-delete-confirm", label, BtnKind::Danger);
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
                    "agent-delete-cancel",
                    tr("ui.catalog.delete.keep"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.agents.delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    dialog("agent-delete-dialog", 520., panel)
}

/// Esc: closes the "new" or "delete" dialog, unless it is working. `true` when one closed.
pub fn close_dialog(shell: &mut Shell) -> bool {
    let st = &mut shell.agents;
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
