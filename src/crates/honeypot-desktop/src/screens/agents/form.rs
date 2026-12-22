//! The state of the form view of one agent, and its checks.

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::*;
use honeypot_config::model::{AgentDef, Effort, PermissionPolicy};
use honeypot_core::HarnessKind;

use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_client::config::PERMISSION_CATEGORIES;
use honeypot_ui::i18n::tr;
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};

/// The form view of one agent. `base` is the definition it was filled from: the fields the
/// form does not show (MCP servers, learned permissions) travel in it untouched.
pub(super) struct AgentForm {
    pub(super) base: AgentDef,
    pub(super) harness: HarnessKind,
    pub(super) effort: Option<Effort>,
    pub(super) user_settings: bool,
    pub(super) fallback: Option<String>,
    /// One per [`PERMISSION_CATEGORIES`]: the choice and its patterns.
    pub(super) permissions: Vec<(PermissionChoice, Entity<InputState>)>,
    pub(super) model: Entity<InputState>,
    pub(super) instructions: Entity<TextareaState>,
    pub(super) skills: Entity<InputState>,
    pub(super) tools_allow: Entity<InputState>,
    pub(super) tools_deny: Entity<InputState>,
}

pub(super) const EFFORTS: [Option<Effort>; 5] = [
    None,
    Some(Effort::Low),
    Some(Effort::Medium),
    Some(Effort::High),
    Some(Effort::Max),
];

pub(super) fn effort_key(effort: Option<Effort>) -> &'static str {
    match effort {
        None => "ui.catalog.effort.default",
        Some(Effort::Low) => "ui.catalog.effort.low",
        Some(Effort::Medium) => "ui.catalog.effort.medium",
        Some(Effort::High) => "ui.catalog.effort.high",
        Some(Effort::Max) => "ui.catalog.effort.max",
    }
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
    pub(super) fn def(&self, cx: &App) -> AgentDef {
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
    pub(super) fn errors(&self, cx: &App) -> Vec<(&'static str, SharedString)> {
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
