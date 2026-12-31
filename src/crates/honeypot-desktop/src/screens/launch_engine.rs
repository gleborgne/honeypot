//! Per-run harness, model, effort and permissions for single-agent launches.
use super::engine_fields::{ModelPlace, offers};
use super::engine_picker::{self, Engine, Look, Pick};
use super::pickers::{self, Menu, Place};
use super::project_form::text_input;
use super::thread::agent_controls;
use crate::app::Shell;
use crate::harness_models;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_client::EngineChoice;
use honeypot_config::single_agent;
use honeypot_core::HarnessKind;
use honeypot_core::ProjectId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::HARNESSES;
use honeypot_view::safety_mode::{SAFETY_MODES, SafetyMode};

pub struct Fields {
    agent: Agent,
    pub(super) harness: Option<HarnessKind>,
    model: Entity<InputState>,
    effort: Option<String>,
    safety: Option<SafetyMode>,
}
/// What the file of an agent says.
#[derive(Clone, PartialEq)]
struct Agent {
    name: String,
    harness: String,
    engine: EngineChoice,
}

/// What a launch says of the engine: nothing when it is the one of the agent, whose file may
/// change before the run starts.
fn engine_of_launch(
    own: &EngineChoice,
    harness: Option<HarnessKind>,
    model: &str,
    effort: Option<&str>,
) -> Option<EngineChoice> {
    let model = model.trim();
    let wanted = EngineChoice {
        harness,
        permissions: None,
        model: (!model.is_empty()).then(|| model.to_owned()),
        effort: effort.map(str::to_owned),
    };
    (wanted != *own).then_some(wanted)
}

type Access = fn(&mut Shell) -> Option<&mut Option<Fields>>;

pub fn sync(
    shell: &mut Shell,
    place: Place,
    scope: &[ProjectId],
    launcher: Option<&str>,
    access: Access,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let agent = launcher.and_then(single_agent).and_then(|name| {
        let agents = place.side(shell).client.agents(scope.first()).ok()?;
        let agent = agents.into_iter().find(|a| a.name == name)?;
        Some(Agent {
            name: agent.name,
            harness: agent.harness,
            engine: EngineChoice {
                harness: None,
                permissions: None,
                model: agent.model,
                effort: agent.effort,
            },
        })
    });

    let Some(slot) = access(shell) else { return };
    if slot.as_ref().map(|s| &s.agent) == agent.as_ref() {
        return;
    }
    *slot = agent.map(|agent| {
        let model = text_input(tr("ui.catalog.models.default"), window, cx);
        cx.subscribe_in(
            &model,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();

        model.update(cx, |input, cx| {
            input.set_value(agent.engine.model.clone().unwrap_or_default(), window, cx)
        });
        Fields {
            harness: None,
            effort: agent.engine.effort.clone(),
            model,
            agent,
            safety: None,
        }
    });
}

impl Fields {
    fn harness(&self) -> String {
        self.harness
            .map_or_else(|| self.agent.harness.clone(), |kind| kind.to_string())
    }

    fn set_harness(
        &mut self,
        kind: Option<HarnessKind>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        if self.harness == kind {
            return;
        }
        self.harness = kind;
        let defaults = kind.is_none().then_some(&self.agent.engine);
        self.effort = defaults.and_then(|e| e.effort.clone());
        let model = defaults.and_then(|e| e.model.clone()).unwrap_or_default();
        self.model
            .update(cx, |input, cx| input.set_value(model, window, cx));
    }

    pub(super) fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Shell>) {
        match pick {
            Pick::AsAgent => {}
            Pick::Effort(effort) => self.effort = effort,
            Pick::Model { harness, model } => {
                let other = harness != self.agent.harness;
                let kind = other.then(|| harness_models::kind(&harness)).flatten();
                self.set_harness(kind, window, cx);
                if !offers(&harness, &model, self.effort.as_deref()) {
                    self.effort = None;
                }
                self.model
                    .update(cx, |input, cx| input.set_value(model, window, cx));
            }
        }
    }

    pub fn choice(&self, cx: &App) -> Option<EngineChoice> {
        let model = self.model.read(cx).value();
        let changed = engine_of_launch(
            &self.agent.engine,
            self.harness,
            &model,
            self.effort.as_deref(),
        );
        match self.safety {
            None => changed,
            Some(mode) => Some(EngineChoice {
                permissions: Some(mode.policy()),
                ..changed.unwrap_or_else(|| self.agent.engine.clone())
            }),
        }
    }
}
/// The current harness first. ACP requires an agent with its own command.
pub(super) fn harnesses(own: &str) -> Vec<String> {
    let others = HARNESSES.into_iter().filter(|h| *h != HarnessKind::Acp);
    let others = others.map(|h| h.to_string()).filter(|h| h != own);
    std::iter::once(own.to_owned()).chain(others).collect()
}

fn safety_label(mode: Option<SafetyMode>) -> &'static str {
    mode.map_or("ui.launch.inherit", SafetyMode::title_key)
}

fn field(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(240.))
        .gap_1()
        .child(section_label(tr(title)))
        .child(content)
}

/// What the agent runs on, in one button.
pub fn engine(
    shell: &Shell,
    st: &Fields,
    menu: Menu,
    look: Look,
    access: Access,
    cx: &mut Context<Shell>,
) -> Div {
    let engine = Engine {
        id: "launch-engine",
        menu,
        look,
        harnesses: harnesses(&st.agent.harness),
        harness: st.harness(),
        model: st.model.read(cx).value().to_string(),
        effort: st.effort.clone(),
        models: true,
        efforts: true,
        defaults: true,
        opens: None,
        of_role: None,
        busy: false,
    };
    let pick = move |shell: &mut Shell, pick, window: &mut Window, cx: &mut Context<Shell>| {
        if let Some(st) = access(shell).and_then(Option::as_mut) {
            st.pick(pick, window, cx);
        }
    };
    engine_picker::picker(shell, engine, pick, cx)
}

/// What the agent may do alone.
pub fn safety(
    shell: &Shell,
    st: &Fields,
    menu: Menu,
    look: Look,
    access: Access,
    cx: &mut Context<Shell>,
) -> Div {
    let title = tr("ui.launch.safety");
    let name = tr(safety_label(st.safety));
    let open = shell.open_menu == Some(menu);
    let button = match look {
        Look::Field => pickers::select("launch-safety", title.clone(), name, open)
            .w_full()
            .on_click(cx.listener(move |shell, _, _, cx| pickers::toggle(shell, menu, cx))),
        Look::Flat => {
            let color = match st.safety {
                Some(SafetyMode::FullAccess) => theme::DANGER,
                _ => theme::TEXT,
            };
            let label = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_1p5()
                .text_color(c(color))
                .child(icon_colored(AppIcon::Shield, ICON, color))
                .child(div().min_w_0().truncate().child(name));
            let label = label.into_any_element();
            agent_controls::menu_button("launch-safety", menu, title.clone(), label, cx)
        }
    };
    let list = open.then(|| {
        let mut list = pickers::menu_box("launch-settings")
            .w(px(360.))
            .child(pickers::menu_title(title));
        for mode in std::iter::once(None).chain(SAFETY_MODES.map(Some)) {
            let row = agent_controls::choice(
                format!("launch-safety-{mode:?}"),
                tr(safety_label(mode)).to_string(),
                mode.map(|mode| tr(mode.hint_key()).to_string()),
                mode == st.safety,
                theme::TEXT,
            );
            list = list.child(row.on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                if let Some(st) = access(shell).and_then(Option::as_mut) {
                    st.safety = mode;
                }
                cx.notify();
            })));
        }
        match look {
            Look::Field => pickers::below(list, false),
            Look::Flat => agent_controls::above(list, false),
        }
    });
    div().relative().min_w_0().child(button).children(list)
}

/// The two fields of a form, one beside the other.
pub fn render(
    shell: &Shell,
    fields: Option<&Fields>,
    place: ModelPlace,
    access: Access,
    cx: &mut Context<Shell>,
) -> Div {
    let Some(st) = fields else {
        return muted(tr("ui.new.options.recipe"));
    };
    let engine = engine(shell, st, Menu::Models(place), Look::Field, access, cx);
    let safety = safety(
        shell,
        st,
        Menu::LaunchSafety(place),
        Look::Field,
        access,
        cx,
    );
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(field("ui.talk.model", engine))
                .child(field("ui.launch.safety", safety)),
        )
        .children(st.safety.map(|mode| muted(tr(mode.hint_key()))))
}

#[cfg(test)]
mod tests {
    use super::{EngineChoice, engine_of_launch, harnesses};

    #[test]
    fn the_picker_keeps_the_current_harness_first_and_only_once() {
        for current in ["claude", "codex", "acp"] {
            let choices = harnesses(current);
            assert_eq!(choices[0], current);
            assert!(choices.iter().any(|name| name == "claude"));
            assert!(choices.iter().any(|name| name == "codex"));
            assert!(
                choices[1..]
                    .iter()
                    .all(|name| name != current && name != "acp")
            );
        }
    }

    #[test]
    fn a_launch_names_the_engine_only_when_it_is_another_one() {
        let engine = |model: Option<&str>, effort: Option<&str>| EngineChoice {
            harness: None,
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            permissions: None,
        };
        let own = engine(Some("sonnet"), Some("high"));
        assert_eq!(engine_of_launch(&own, None, " sonnet ", Some("high")), None);
        assert_eq!(
            engine_of_launch(&own, None, "opus", Some("high")),
            Some(engine(Some("opus"), Some("high")))
        );
        let switched =
            engine_of_launch(&own, Some(honeypot_core::HarnessKind::Codex), "", None).unwrap();
        assert_eq!(switched.harness, Some(honeypot_core::HarnessKind::Codex));
        assert_eq!((switched.model, switched.effort), (None, None));
        // The default of the harness is a choice too.
        assert_eq!(
            engine_of_launch(&own, None, "", None),
            Some(engine(None, None))
        );
    }
}
