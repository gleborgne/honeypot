//! The panel of a new chat (§9): its agent, its harness and its model.

use gpui_kit::*;

use super::ChatsState;
use crate::app::Shell;
use crate::screens::engine_fields::{ModelPlace, model_field};
use crate::screens::pickers::Menu;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::viewmodel;

impl ChatsState {
    /// The harness the new chat will run on, as the agent file spells it.
    fn form_engine(&self) -> String {
        let agent = self.form_agent.as_deref().unwrap_or(viewmodel::CHAT_AGENT);
        let of_agent = || self.agent_settings.iter().find(|a| a.name == agent);
        let harness = self.form_harness.as_deref();
        harness
            .or_else(|| of_agent().map(|a| a.harness.as_str()))
            .map(crate::harness_check::normalize)
            .unwrap_or_default()
    }
}

/// The panel of a new chat: agent, harness and model (§9: fixed at creation).
pub(super) fn form(
    st: &ChatsState,
    usage: &[HarnessUsage],
    open: Option<Menu>,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let harnesses = viewmodel::chat_harnesses(usage);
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

    let mut harness = div().flex().flex_wrap().gap_1p5();
    // Without a `chat` agent there is no harness to take from the agent by default.
    if has_chat_agent || st.form_agent.is_some() {
        harness = harness.child(
            choice(
                "nc-harness-agent",
                tr("ui.chats.new_harness_agent"),
                st.form_harness.is_none(),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                change_engine(this, |st| st.form_harness = None, window, cx);
            })),
        );
    }
    for name in &harnesses {
        let pick = name.clone();
        harness = harness.child(
            choice(
                format!("nc-harness-{name}"),
                name.clone(),
                st.form_harness.as_deref() == Some(name.as_str()),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                let pick = Some(pick.clone());
                change_engine(this, |st| st.form_harness = pick, window, cx);
            })),
        );
    }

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
        .child(field(
            tr("ui.chats.new_harness"),
            harness.into_any_element(),
        ))
        .child(field(
            tr("ui.chats.new_model"),
            model_field(
                ModelPlace::Chat,
                &st.form_engine(),
                &st.form_model,
                open,
                set_form_model,
                cx,
            )
            .into_any_element(),
        ))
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
