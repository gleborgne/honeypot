//! Per-run harness, model, effort and permissions for single-agent launches.
use super::catalog_kit::harness_label;
use super::engine_fields::{ModelPlace, effort_label, model_field, offers};
use super::pickers::{self, Menu, Place};
use super::project_form::text_input;
use crate::app::Shell;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_client::EngineChoice;
use honeypot_config::single_agent;
use honeypot_core::HarnessKind;
use honeypot_core::ProjectId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::safety_mode::{SAFETY_MODES, SafetyMode};
use honeypot_view::thread::{harness_title, session};
use honeypot_view::{
    catalog_draft::HARNESSES,
    engine_choice::{self, EffortNote},
};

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

    pub fn summary(&self, cx: &App) -> Vec<String> {
        let mut said = Vec::new();
        said.push(harness_title(&self.harness()));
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

#[allow(clippy::too_many_arguments)]
fn dropdown<T: Clone + PartialEq + 'static>(
    shell: &Shell,
    menu: Menu,
    title: &'static str,
    current: T,
    options: impl IntoIterator<Item = T>,
    label: impl Fn(&T) -> SharedString,
    change: impl Fn(&mut Shell, T, &mut Window, &mut Context<Shell>) + Copy + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let open = shell.open_menu == Some(menu);
    let button = pickers::select(title, tr(title), label(&current), open)
        .on_click(cx.listener(move |shell, _, _, cx| pickers::toggle(shell, menu, cx)));
    let list = open.then(|| {
        let mut list = pickers::menu_box("launch-settings");
        for (i, item) in options.into_iter().enumerate() {
            let row = pickers::menu_row(
                format!("{title}-{i}"),
                label(&item).to_string(),
                String::new(),
                item == current,
            );
            list = list.child(row.on_click(cx.listener(move |shell, _, window, cx| {
                shell.open_menu = None;
                change(shell, item.clone(), window, cx);
                cx.notify();
            })));
        }
        pickers::below(list, false)
    });
    field(title, div().relative().child(button).children(list))
}

fn field(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(174.))
        .gap_1()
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
    let selected = st.harness();
    let harness = selected.as_str();
    let own = &st.agent.harness;
    let harnesses = dropdown(
        shell,
        Menu::LaunchHarness(place),
        "ui.agents.harness",
        st.harness,
        std::iter::once(None).chain(
            HARNESSES
                .into_iter()
                .filter(|h| *h != HarnessKind::Acp && h.to_string() != *own)
                .map(Some),
        ),
        |kind| {
            kind.map_or_else(
                || harness_label(own),
                |kind| harness_label(&kind.to_string()),
            )
        },
        move |shell, kind, window, cx| {
            if let Some(st) = access(shell).and_then(Option::as_mut) {
                st.set_harness(kind, window, cx);
            }
        },
        cx,
    );
    let models = model_field(
        place,
        harness,
        &st.model,
        shell.open_menu,
        move |shell, model, window, cx| {
            let Some(st) = access(shell).and_then(Option::as_mut) else {
                return;
            };
            if !offers(&st.harness(), &model, st.effort.as_deref()) {
                st.effort = None;
            }
            st.model
                .update(cx, |input, cx| input.set_value(model, window, cx));
        },
        cx,
    );
    let model = st.model.read(cx).value();
    let choices = engine_choice::effort_choices(
        crate::harness_models::list(harness).as_deref(),
        model.trim(),
        st.effort.as_deref(),
    );
    let efforts = dropdown(
        shell,
        Menu::LaunchEffort(place),
        "ui.agents.effort",
        st.effort.clone(),
        std::iter::once(None).chain(choices.levels.into_iter().map(Some)),
        |level| effort_label(level.as_deref()),
        move |shell, level, _, _| {
            if let Some(st) = access(shell).and_then(Option::as_mut) {
                st.effort = level;
            }
        },
        cx,
    );
    let safety = dropdown(
        shell,
        Menu::LaunchSafety(place),
        "ui.launch.safety",
        st.safety,
        std::iter::once(None).chain(SAFETY_MODES.map(Some)),
        |mode| tr(safety_label(*mode)),
        move |shell, mode, _, _| {
            if let Some(st) = access(shell).and_then(Option::as_mut) {
                st.safety = mode;
            }
        },
        cx,
    );
    let note = choices.note.map(|note| {
        muted(tr(match note {
            EffortNote::NoSetting => "ui.catalog.effort.no_setting",
            EffortNote::NotOffered => "ui.catalog.effort.not_offered",
        }))
    });
    let pair = || div().flex().flex_1().min_w(px(310.)).flex_wrap().gap_2();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .child(
                    pair()
                        .child(harnesses.min_w(px(132.)))
                        .child(field("ui.agents.model", models).min_w(px(194.))),
                )
                .child(
                    pair()
                        .child(efforts.min_w(px(142.)))
                        .child(safety.min_w(px(182.))),
                ),
        )
        .children(note)
        .children(st.safety.map(|mode| muted(tr(mode.hint_key()))))
}

#[cfg(test)]
mod tests {
    use super::{EngineChoice, engine_of_launch};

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
