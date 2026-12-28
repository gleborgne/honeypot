//! Per-run model, effort and permissions for single-agent launches.
use super::engine_fields::{ModelPlace, effort_field, model_field, offers};
use super::pickers::Place;
use super::project_form::text_input;
use crate::app::Shell;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_client::EngineChoice;
use honeypot_config::single_agent;
use honeypot_core::ProjectId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::safety_mode::{SAFETY_MODES, SafetyMode};
use honeypot_view::thread::{harness_title, session};

pub struct Fields {
    agent: Agent,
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
fn engine_of_launch(own: &EngineChoice, model: &str, effort: Option<&str>) -> Option<EngineChoice> {
    let model = model.trim();
    let wanted = EngineChoice {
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
            effort: agent.engine.effort.clone(),
            model,
            agent,
            safety: None,
        }
    });
}

impl Fields {
    pub fn choice(&self, cx: &App) -> Option<EngineChoice> {
        let model = self.model.read(cx).value();
        let changed = engine_of_launch(&self.agent.engine, &model, self.effort.as_deref());
        match self.safety {
            None => changed,
            Some(mode) => Some(EngineChoice {
                permissions: Some(mode.policy()),
                ..changed.unwrap_or_else(|| self.agent.engine.clone())
            }),
        }
    }

    pub fn summary(&self, cx: &App) -> Vec<String> {
        let mut said = Vec::new();
        let agent = &self.agent;
        said.push(harness_title(&agent.harness));
        let model = self.model.read(cx).value();
        said.push(match model.trim() {
            "" => tr("ui.new.options.default_model").to_string(),
            model => model.to_owned(),
        });
        said.extend(self.effort.as_deref().map(session::effort_line));

        said.push(tr(safety_label(self.safety)).to_string());
        said
    }
}

fn safety_label(mode: Option<SafetyMode>) -> &'static str {
    mode.map_or("ui.launch.inherit", SafetyMode::title_key)
}

fn field(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(280.))
        .gap_1p5()
        .child(section_label(tr(title)))
        .child(content)
}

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
    let agent = &st.agent;
    let harness = agent.harness.as_str();
    let models = model_field(
        place,
        harness,
        &st.model,
        shell.open_menu,
        move |shell, model, window, cx| {
            let Some(st) = access(shell).and_then(Option::as_mut) else {
                return;
            };
            let harness = &st.agent.harness;
            if !offers(harness, &model, st.effort.as_deref()) {
                st.effort = None;
            }
            st.model
                .update(cx, |input, cx| input.set_value(model, window, cx));
        },
        cx,
    );
    let model = st.model.read(cx).value();
    let efforts = effort_field(
        "new-effort",
        harness,
        model.trim(),
        st.effort.as_deref(),
        false,
        move |shell, effort, _, cx| {
            if let Some(st) = access(shell).and_then(Option::as_mut) {
                st.effort = effort;
            }
            cx.notify();
        },
        cx,
    );
    let mut safety = div().flex().flex_wrap().gap_1p5();
    for mode in std::iter::once(None).chain(SAFETY_MODES.map(Some)) {
        let item = choice(
            safety_label(mode),
            tr(safety_label(mode)),
            mode == st.safety,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(fields) = access(shell).and_then(Option::as_mut) {
                fields.safety = mode;
            }
            cx.notify();
        }));
        safety = safety.child(item);
    }
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(field("ui.agents.model", models))
                .child(field("ui.agents.effort", efforts)),
        )
        .child(section_label(tr("ui.launch.safety")))
        .child(safety)
        .children(st.safety.map(|mode| muted(tr(mode.hint_key()))))
        .child(muted(tr("ui.new.options.engine_hint")))
}

#[cfg(test)]
mod tests {
    use super::{EngineChoice, engine_of_launch};

    #[test]
    fn a_launch_names_the_engine_only_when_it_is_another_one() {
        let engine = |model: Option<&str>, effort: Option<&str>| EngineChoice {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            permissions: None,
        };
        let own = engine(Some("sonnet"), Some("high"));
        assert_eq!(engine_of_launch(&own, " sonnet ", Some("high")), None);
        assert_eq!(
            engine_of_launch(&own, "opus", Some("high")),
            Some(engine(Some("opus"), Some("high")))
        );
        // The default of the harness is a choice too.
        assert_eq!(engine_of_launch(&own, "", None), Some(engine(None, None)));
    }
}
