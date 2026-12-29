//! The panel of a new chat (§9): its agent, its harness and its model.

use gpui_kit::*;

use super::ChatsState;
use crate::app::Shell;
use crate::harness_check::normalize;
use crate::harness_models;
use crate::screens::engine_fields::ModelPlace;
use crate::screens::engine_picker::{self, Engine, Look, Pick};
use crate::screens::pickers::Menu;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::viewmodel;

impl ChatsState {
    /// The harness the new chat will run on, as the agent file spells it.
    fn form_engine(&self) -> String {
        let harness = self.form_harness.as_deref().map(normalize);
        harness
            .or_else(|| self.agent_engine().map(|(harness, _)| harness))
            .unwrap_or_default()
    }

    /// The harness and the model of the agent chosen, as its file says.
    fn agent_engine(&self) -> Option<(String, Option<String>)> {
        let name = self.form_agent.as_deref().unwrap_or(viewmodel::CHAT_AGENT);
        let agent = self.agent_settings.iter().find(|a| a.name == name)?;
        let model = Some(agent.model.clone()).filter(|m| !m.trim().is_empty());
        Some((normalize(&agent.harness), model))
    }
}

/// The panel of a new chat: agent, harness and model (§9: fixed at creation).
pub(super) fn form(shell: &Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let st = &shell.chats;
    let harnesses = viewmodel::chat_harnesses(&shell.store.counters.harnesses);
    let has_chat_agent = st.has_chat_agent();

    let mut agents = div().flex().flex_wrap().gap_1p5().child(
        choice(
            "nc-agent-default",
            tr("ui.chats.new_agent_default"),
            st.form_agent.is_none(),
        )
        .on_click(cx.listener(|this, _, window, cx| {
            change_engine(this, |st| st.form_agent = None, window, cx);
        })),
    );
    for name in &st.agents {
        let pick = name.clone();
        agents = agents.child(
            choice(
                format!("nc-agent-{name}"),
                name.clone(),
                st.form_agent.as_deref() == Some(name.as_str()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let pick = Some(pick.clone());
                change_engine(this, |st| st.form_agent = pick, window, cx);
            })),
        );
    }

    // Without a `chat` agent the first harness is taken: that is what the service would do.
    let own = st.agent_engine();
    let harness = st.form_engine();
    let mut harnesses: Vec<String> = harnesses.iter().map(|h| normalize(h)).collect();
    if !harness.is_empty() && !harnesses.contains(&harness) {
        harnesses.insert(0, harness.clone());
    }
    let of_agent = own.as_ref().filter(|(own, _)| *own == harness);
    let typed = st.form_model.read(cx).value().trim().to_owned();
    let engine = Engine {
        id: "nc-engine",
        menu: Menu::Models(ModelPlace::Chat),
        look: Look::Field,
        harnesses,
        // Left empty, the model is the one of the agent.
        model: match of_agent {
            Some((_, Some(model))) if typed.is_empty() => model.clone(),
            _ => typed,
        },
        harness,
        effort: None,
        models: true,
        efforts: false,
        defaults: true,
        busy: false,
    };
    let own = own.map(|(harness, _)| harness);
    let pick = move |shell: &mut Shell, pick, window: &mut Window, cx: &mut Context<Shell>| {
        if let Pick::Model { harness, model } = pick {
            // An empty model is the one of the agent: the default of the harness says its name.
            let list = harness_models::list(&harness).filter(|_| model.is_empty());
            let default = list.and_then(|list| Some(list.default.as_ref()?.id.clone()));
            let model = default.unwrap_or(model);
            // The harness of the agent stays the one of its file.
            shell.chats.form_harness = (own.as_ref() != Some(&harness)).then_some(harness);
            set_form_model(shell, model, window, cx);
        }
    };
    let engine = engine_picker::picker(shell, engine, pick, cx);

    let field = |label: SharedString, content: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label(label))
            .child(content)
    };
    let mut panel = card().p_3().gap_3().mb_1();
    if !has_chat_agent {
        panel = panel.child(muted(tr("ui.chats.new_no_agent")));
    }
    panel
        .child(field(tr("ui.chats.new_agent"), agents.into_any_element()))
        .child(field(tr("ui.chats.new_model"), engine.into_any_element()))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button("nc-create", tr("ui.chats.new_create"), BtnKind::Primary)
                        .on_click(cx.listener(|this, _, window, cx| create_chat(this, window, cx))),
                )
                .child(
                    button("nc-cancel", tr("ui.chats.new_cancel"), BtnKind::Ghost).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.chats.form_open = false;
                            cx.notify();
                        }),
                    ),
                ),
        )
}

/// Another agent or harness. When the harness changes, the model goes back to its default: the
/// old name means nothing to the new one.
fn change_engine(
    shell: &mut Shell,
    change: impl FnOnce(&mut ChatsState),
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let before = shell.chats.form_engine();
    change(&mut shell.chats);
    if shell.chats.form_engine() != before {
        set_form_model(shell, String::new(), window, cx);
    }
    cx.notify();
}

fn set_form_model(shell: &mut Shell, model: String, window: &mut Window, cx: &mut Context<Shell>) {
    let input = &shell.chats.form_model;
    input.update(cx, |input, cx| input.set_value(model, window, cx));
}

fn create_chat(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.chats;
    let Some(project) = st.project.clone() else {
        return;
    };
    let request = viewmodel::new_chat(
        st.form_agent.as_deref(),
        st.form_harness.as_deref(),
        &st.form_model.read(cx).value(),
        st.has_chat_agent(),
        &viewmodel::chat_harnesses(&shell.store.counters.harnesses),
    );
    shell.call(
        window,
        cx,
        move |client| client.create_chat(&project, request),
        |shell, id, window, cx| {
            shell.chats.selected = Some(id);
            shell.chats.form_open = false;
            shell.chats.drawer = None;
            set_form_model(shell, String::new(), window, cx);
        },
    );
}
