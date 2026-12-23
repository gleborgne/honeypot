//! The state of the form view of one agent, and its checks.

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;
use honeypot_config::model::{AgentDef, Effort, PermissionPolicy};
use honeypot_core::HarnessKind;
use honeypot_core::command_line::split_command;

use crate::app::Shell;
use crate::screens::catalog_kit::*;
use crate::screens::engine_fields;
use honeypot_client::config::PERMISSION_CATEGORIES;
use honeypot_ui::i18n::tr;
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};

/// The form view of one agent. `base` is the definition it was filled from: the fields the
/// form does not show (MCP servers) travel in it untouched.
pub(super) struct AgentForm {
    pub(super) base: AgentDef,
    pub(super) harness: HarnessKind,
    pub(super) effort: Option<Effort>,
    pub(super) user_settings: bool,
    pub(super) fallback: Option<String>,
    /// One per [`PERMISSION_CATEGORIES`]: the choice and its patterns.
    pub(super) permissions: Vec<(PermissionChoice, Entity<InputState>)>,
    /// What "Always allow" remembered for this agent, less the rules taken out here.
    pub(super) learned: PermissionPolicy,
    pub(super) model: Entity<InputState>,
    /// The command that starts the agent: shown for the `acp` harness only.
    pub(super) command: Entity<InputState>,
    pub(super) instructions: Entity<TextareaState>,
    pub(super) skills: Entity<InputState>,
    pub(super) tools_allow: Entity<InputState>,
    pub(super) tools_deny: Entity<InputState>,
}

impl AgentForm {
    pub(super) fn new(def: AgentDef, window: &mut Window, cx: &mut Context<Shell>) -> Self {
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
        let command = text_input(
            def.command.as_deref().unwrap_or_default(),
            tr("ui.catalog.agent.command_placeholder"),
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
            effort: def.effort.clone(),
            user_settings: def.user_settings,
            fallback: def.fallback.clone(),
            permissions,
            learned: def.learned_permissions.clone(),
            model,
            command,
            instructions,
            skills,
            tools_allow,
            tools_deny,
            base: def,
        }
    }

    /// The definition the form describes.
    pub(super) fn def(&self, cx: &App) -> AgentDef {
        let value = |input: &Entity<InputState>| input.read(cx).value().to_string();
        let mut def = self.base.clone();
        def.harness = self.harness;
        def.effort = self.effort.clone();
        def.user_settings = self.user_settings;
        def.fallback = self.fallback.clone();
        let model = value(&self.model);
        def.model = (!model.trim().is_empty()).then(|| model.trim().to_owned());
        let command = value(&self.command);
        def.command = (self.harness == HarnessKind::Acp && !command.trim().is_empty())
            .then(|| command.trim().to_owned());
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
        def.learned_permissions = self.learned.clone();
        def
    }

    /// Another harness: its models are others, so the model goes back to its default, or to
    /// what the file says for this harness.
    pub(super) fn set_harness(
        &mut self,
        harness: HarnessKind,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        if harness == self.harness {
            return;
        }
        self.harness = harness;
        let mut model = String::new();
        if harness == self.base.harness {
            model = self.base.model.clone().unwrap_or_default();
            self.effort = self.base.effort.clone();
        }
        self.set_model(model, window, cx);
    }

    /// A model chosen in the list. An effort it does not offer goes back to the default.
    pub(super) fn set_model(
        &mut self,
        model: String,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let effort = self.effort.as_ref().map(Effort::as_str);
        if !engine_fields::offers(&self.harness.to_string(), &model, effort) {
            self.effort = None;
        }
        self.model
            .update(cx, |input, cx| input.set_value(model, window, cx));
    }

    /// Fields the form cannot save as they are: `(category or "command", message)`.
    pub(super) fn errors(&self, cx: &App) -> Vec<(&'static str, SharedString)> {
        let mut errors = Vec::new();
        if self.harness == HarnessKind::Acp
            && split_command(&self.command.read(cx).value()).is_none()
        {
            errors.push(("command", tr("ui.catalog.agent.command_required")));
        }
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
