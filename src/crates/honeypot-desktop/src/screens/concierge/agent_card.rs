//! The agent of the concierge on its settings page: creating it, choosing its model.

use gpui_kit::*;

use super::requests::{create_agent, open_agent_file, save_agent};
use crate::app::Shell;
use crate::harness_check;
use crate::screens::engine_fields::{ModelPlace, effort_field, model_field, offers};
use crate::screens::global_settings::{harness_label, mono, page_card};
use honeypot_client::concierge::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::guide::for_concierge;
use honeypot_view::viewmodel;

// ------------------------------------------------------------------ the settings page

/// Harness chips; `current` is chosen. A harness known to be missing says so below.
fn harness_chips(
    prefix: &'static str,
    harnesses: &[String],
    current: Option<&str>,
    busy: bool,
    pick: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut chips = div().flex().flex_wrap().gap_1p5();
    for name in harnesses {
        let selected = current == Some(name.as_str());
        let mut chip = choice(
            SharedString::from(format!("{prefix}-{name}")),
            harness_label(name),
            selected,
        );
        if !busy && !selected {
            let (name, pick) = (name.clone(), pick.clone());
            chip = chip.on_click(
                cx.listener(move |shell, _, window, cx| pick(shell, name.clone(), window, cx)),
            );
        }
        chips = chips.child(chip);
    }
    let mut column = div().flex().flex_col().gap_1().child(chips);
    if current.is_some_and(harness_check::is_missing) {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(theme::text_meta())
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(tr("ui.concierge.settings.harness_missing")),
        );
    }
    column
}

/// A label above its control, with an optional help line below.
fn field(label: &'static str, control: impl IntoElement, help: Option<SharedString>) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
        .child(control);
    if let Some(help) = help {
        column = column.child(muted(help));
    }
    column
}

/// The harnesses the concierge can run on, as the agent file spells them (lowercase, once each).
pub(super) fn harness_names(shell: &Shell) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in viewmodel::chat_harnesses(&shell.store.counters.harnesses) {
        let name = name.to_ascii_lowercase();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    for_concierge(&out)
}

/// Puts a model in the form of the agent to create. An effort it does not offer goes back to
/// the default.
fn draft_model(shell: &mut Shell, model: String, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.concierge_page;
    let harness = st.draft_harness.as_deref().unwrap_or_default();
    if !offers(harness, &model, st.draft_effort.as_deref()) {
        st.draft_effort = None;
    }
    st.draft_model
        .update(cx, |input, cx| input.set_value(model, window, cx));
    cx.notify();
}

/// Saves another model, and another harness when there is one (its models are others: the old
/// name means nothing to it). An effort the model does not offer goes back to the default.
fn save_engine(
    shell: &mut Shell,
    harness: Option<String>,
    model: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if shell.concierge_page.saving {
        return;
    }
    let view = shell.store.concierge.as_ref();
    let Some(agent) = view.and_then(|v| v.agent.as_ref()) else {
        return;
    };
    let engine = harness.as_deref().unwrap_or(&agent.harness);
    let keep = offers(engine, model, agent.effort.as_deref());
    let patch = AgentPatch {
        effort: (!keep).then_some(None),
        harness,
        ..AgentPatch::model(model)
    };
    save_agent(shell, patch, window, cx);
}

/// No agent file yet: explain, choose, create.
pub(super) fn create_card(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.concierge_page;
    let harnesses = harness_names(shell);
    let busy = st.creating;
    let harness = st.draft_harness.as_deref().unwrap_or_default();
    let ready = st.draft_harness.is_some() && !busy;
    let mut enable = button(
        "concierge-enable",
        tr(if busy {
            "ui.concierge.settings.enabling"
        } else {
            "ui.concierge.settings.enable"
        }),
        BtnKind::Primary,
    );
    enable = if ready {
        enable.on_click(cx.listener(|shell, _, window, cx| create_agent(shell, window, cx)))
    } else {
        enable.opacity(0.5)
    };
    page_card("ui.concierge.settings.agent")
        .child(muted(tr("ui.concierge.settings.intro")))
        .child(field(
            "ui.concierge.settings.harness",
            harness_chips(
                "concierge-new-harness",
                &harnesses,
                st.draft_harness.as_deref(),
                busy,
                |shell, name, window, cx| {
                    shell.concierge_page.draft_harness = Some(name);
                    // The models of the other harness mean nothing to this one.
                    draft_model(shell, String::new(), window, cx);
                },
                cx,
            ),
            None,
        ))
        .child(field(
            "ui.concierge.settings.model",
            model_field(
                ModelPlace::ConciergeNew,
                harness,
                &st.draft_model,
                shell.open_menu,
                draft_model,
                cx,
            ),
            None,
        ))
        .child(field(
            "ui.concierge.settings.effort",
            effort_field(
                "concierge-new-effort",
                harness,
                &st.draft_model.read(cx).value(),
                st.draft_effort.as_deref(),
                busy,
                |shell, effort, _, cx| {
                    shell.concierge_page.draft_effort = effort;
                    cx.notify();
                },
                cx,
            ),
            None,
        ))
        .child(
            div().flex().items_center().gap_3().child(enable).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(muted(tr("ui.concierge.settings.enable_hint"))),
            ),
        )
}

/// The agent file is there but does not read: say what is wrong, offer the editor.
pub(super) fn error_card(error: &str, cx: &mut Context<Shell>) -> Div {
    card()
        .p_4()
        .gap_2()
        .bg(c(theme::DANGER_BG))
        .border_color(c(theme::DANGER_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON))
                .child(tr("ui.concierge.settings.agent_error")),
        )
        .child(mono(error.to_owned()).text_color(c(theme::DANGER)))
        .child(muted(tr("ui.concierge.settings.agent_error_hint")))
        .child(div().flex().child(editor_button(cx)))
}

fn editor_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    icon_button_lines(
        "concierge-open-editor",
        AppIcon::Ide,
        vec![
            tr("ui.concierge.settings.open_editor"),
            tr("ui.concierge.settings.open_editor_hint"),
        ],
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        open_agent_file(shell);
        cx.notify();
    }))
}

pub(super) fn agent_card(
    shell: &Shell,
    view: &ConciergeView,
    agent: &ConciergeAgent,
    cx: &mut Context<Shell>,
) -> Div {
    let st = &shell.concierge_page;
    let busy = st.saving;
    let harnesses = harness_names(shell);
    let fallbacks: Vec<String> = harnesses
        .iter()
        .filter(|h| **h != agent.harness)
        .cloned()
        .collect();

    // Fallback: none, or another harness.
    let mut fallback = div().flex().flex_wrap().gap_1p5();
    let mut none = choice(
        "concierge-fallback-none",
        tr("ui.concierge.settings.no_fallback"),
        agent.fallback.is_none(),
    );
    if !busy && agent.fallback.is_some() {
        none = none.on_click(cx.listener(|shell, _, window, cx| {
            save_agent(shell, AgentPatch::fallback(None), window, cx)
        }));
    }
    fallback = fallback.child(none);
    for name in &fallbacks {
        let selected = agent.fallback.as_deref() == Some(name.as_str());
        let mut chip = choice(
            SharedString::from(format!("concierge-fallback-{name}")),
            harness_label(name),
            selected,
        );
        if !busy && !selected {
            let name = name.clone();
            chip = chip.on_click(cx.listener(move |shell, _, window, cx| {
                save_agent(shell, AgentPatch::fallback(Some(&name)), window, cx)
            }));
        }
        fallback = fallback.child(chip);
    }

    let model_row = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(model_field(
            ModelPlace::Concierge,
            &agent.harness,
            &st.model,
            shell.open_menu,
            |shell, model, window, cx| save_engine(shell, None, &model, window, cx),
            cx,
        )))
        .child(
            icon_button(
                "concierge-model-save",
                AppIcon::Save,
                tr("ui.concierge.settings.model_save"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                let model = shell.concierge_page.model.read(cx).value().to_string();
                save_engine(shell, None, &model, window, cx);
            })),
        );

    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .child(section_label(tr("ui.concierge.settings.agent"))),
        )
        .children(view.agent_path.as_ref().map(|_| editor_button(cx)));

    card()
        .p_4()
        .gap_3()
        .child(title)
        .child(field(
            "ui.concierge.settings.harness",
            harness_chips(
                "concierge-harness",
                &harnesses,
                Some(&agent.harness),
                busy,
                |shell, name, window, cx| save_engine(shell, Some(name), "", window, cx),
                cx,
            ),
            None,
        ))
        .child(field("ui.concierge.settings.model", model_row, None))
        .child(field(
            "ui.concierge.settings.effort",
            effort_field(
                "concierge-effort",
                &agent.harness,
                agent.model.as_deref().unwrap_or_default(),
                agent.effort.as_deref(),
                busy,
                |shell, effort, window, cx| {
                    save_agent(shell, AgentPatch::effort(effort.as_deref()), window, cx)
                },
                cx,
            ),
            None,
        ))
        .child(field(
            "ui.concierge.settings.fallback",
            fallback,
            Some(tr("ui.concierge.settings.fallback_hint")),
        ))
}
