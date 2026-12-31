//! What the human sets for one agent, around its message box: what it may do alone, its model and
//! its effort, how full its context is, and "stop". A harness which cannot do one does not show it.

use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::*;
use honeypot_core::{AccessMode, AgentRef, SettingsChange};

use super::agent_talk::Reader;
use super::state;
use crate::app::Shell;
use crate::screens::account_choice::{self, Work};
use crate::screens::chats;
use crate::screens::conversation::{Composer, Extras};
use crate::screens::engine_picker::{self, Engine, Look, Opens, Pick};
use crate::screens::pickers::{Menu, menu_box, menu_title, toggle};
use honeypot_client::{ConversationRef, ConversationState};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts;
use honeypot_view::thread::session;

/// Height of the buttons of the message box.
const BUTTON: f32 = 36.;

/// The buttons to put in the message box, whose field keeps the menus of two panes apart. An
/// agent which has finished has them too: a message takes its conversation up again. A folded box
/// keeps what must stay in view: what the agent may do alone, and "stop".
pub(super) fn extras(reader: &Reader, message: &Composer, cx: &mut Context<Shell>) -> Extras {
    let (composer, folded) = (message.input.entity_id(), message.folded());
    let Some(transcript) = &reader.page().transcript else {
        return Extras::default();
    };
    let state = &transcript.conversation;
    let controls = state.controls;
    let mut extras = Extras::default();
    if controls.access_mode {
        let agent = ConversationRef::Agent(reader.agent.clone());
        let rights = rights(reader.shell, "agent-rights", &agent, state, composer, cx);
        extras.left.push(rights);
    }
    if !folded {
        extras.left.extend(account(reader, composer, cx));
    }
    if !folded && (controls.model || controls.effort) {
        extras.right.push(model(reader, state, composer, cx));
    }
    if let Some(gauge) = gauge(state).filter(|_| !folded) {
        extras.right.push(gauge);
    }
    if controls.stop_turn && reader.working {
        extras
            .right
            .push(stop(reader.agent.clone(), message.button(), cx));
    }
    extras
}

/// Asks for new settings; the page shows them when the service has them.
fn change(
    shell: &mut Shell,
    conversation: &ConversationRef,
    change: SettingsChange,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let conversation = conversation.clone();
    // A free chat runs on this machine.
    let machine = match conversation {
        ConversationRef::Agent(_) => shell.open_machine(),
        ConversationRef::Chat(_) => None,
    };
    shell.call_to(
        machine,
        window,
        cx,
        move |client| client.change_settings(&conversation, &change),
        |_, _, _, _| {},
    );
    cx.notify();
}

fn stop(agent: AgentRef, side: Pixels, cx: &mut Context<Shell>) -> AnyElement {
    square_button(
        "agent-stop",
        AppIcon::StopTurn,
        vec![tr("ui.talk.stop"), tr("ui.talk.stop.hint")],
        SquareKind::Outline,
    )
    .size(side)
    .on_click(cx.listener(move |shell, _, window, cx| {
        let agent = ConversationRef::Agent(agent.clone());
        shell.call_to(
            shell.open_machine(),
            window,
            cx,
            move |client| client.stop_turn(&agent),
            |_, _, _, _| {},
        );
    }))
    .into_any_element()
}

/// The button of a menu, flat in the message box.
pub(in crate::screens) fn menu_button(
    id: &'static str,
    menu: Menu,
    tip: SharedString,
    label: AnyElement,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    menu_button_with(
        id,
        tip,
        label,
        move |shell, _, cx| toggle(shell, menu, cx),
        cx,
    )
}

/// The same button, whose menu needs more than to be opened.
pub(in crate::screens) fn menu_button_with(
    id: &'static str,
    tip: SharedString,
    label: AnyElement,
    press: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .flex()
        .min_w_0()
        .h(px(BUTTON))
        .px_2()
        .items_center()
        .gap_1p5()
        .rounded(theme::radius_small())
        .text_size(theme::text_secondary())
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(tip.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |shell, _, window, cx| press(shell, window, cx)))
        .child(label)
        .child(icon(AppIcon::ChevronDown, ICON_SMALL));
    with_tooltip(focusable(button), tip)
}

/// A menu over its button: the message box is at the bottom of the window.
pub(in crate::screens) fn above(menu: Stateful<Div>, right: bool) -> Div {
    let (place, anchor) = if right {
        (div().right_0(), Anchor::BottomRight)
    } else {
        (div().left_0(), Anchor::BottomLeft)
    };
    place.absolute().top(px(-6.)).child(deferred(
        anchored()
            .anchor(anchor)
            .snap_to_window_with_margin(px(8.))
            .child(menu),
    ))
}

/// One choice of a menu, with what it means under it.
pub(in crate::screens) fn choice(
    id: String,
    name: String,
    hint: Option<String>,
    on: bool,
    color: theme::Color,
) -> Stateful<Div> {
    let row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .gap_3()
        .px_2()
        .py(px(7.))
        .rounded(theme::radius_small())
        .text_size(theme::text_secondary())
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(name.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_color(c(color))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name),
                )
                .children(hint.map(|hint| {
                    div()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(hint)
                })),
        )
        .child(
            div()
                .flex_none()
                .w(px(ICON))
                .pt(px(2.))
                .children(on.then(|| icon(AppIcon::Check, ICON))),
        );
    focusable(row)
}

fn mode_color(mode: AccessMode) -> theme::Color {
    match mode {
        AccessMode::Full => theme::DANGER,
        _ => theme::TEXT,
    }
}

/// What the agent may do without asking: the button, and its menu when it is open.
pub(in crate::screens) fn rights(
    shell: &Shell,
    id: &'static str,
    to: &ConversationRef,
    state: &ConversationState,
    composer: EntityId,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let menu = Menu::Rights(composer);
    let mode = session::mode_of(state);
    let color = mode_color(mode);
    let label = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .text_color(c(color))
        .child(icon_colored(AppIcon::Shield, ICON, color))
        .child(div().min_w_0().truncate().child(session::mode_name(mode)))
        .into_any_element();
    let button = menu_button(id, menu, tr("ui.talk.mode"), label, cx);
    let list = (shell.open_menu == Some(menu)).then(|| {
        let mut view = menu_box("rights-menu")
            .w(px(360.))
            .child(menu_title(tr("ui.talk.mode")));
        for choose in session::modes(state) {
            let to = to.clone();
            view = view.child(
                choice(
                    format!("mode-{choose:?}"),
                    session::mode_name(choose),
                    Some(session::mode_hint(choose)),
                    choose == mode,
                    mode_color(choose),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let new = SettingsChange {
                        mode: Some(choose),
                        ..SettingsChange::default()
                    };
                    shell.open_menu = None;
                    change(shell, &to, new, window, cx);
                })),
            );
        }
        above(view, false)
    });
    div()
        .relative()
        .min_w_0()
        .child(button)
        .children(list)
        .into_any_element()
}

fn model(
    reader: &Reader,
    state: &ConversationState,
    composer: EntityId,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let task = reader.shell.thread.task.as_ref();
    let harness = task.map_or_else(String::new, |task| {
        state::reach(reader.shell, task, reader.tab).harness
    });
    let to = ConversationRef::Agent(reader.agent.clone());
    live_engine(
        reader.shell,
        "agent-model",
        composer,
        harness,
        state,
        to,
        cx,
    )
    .into_any_element()
}

/// The conversation keeps its harness: another one opens one more agent in the task, or another
/// chat. A chat where nothing was said yet is simply replaced.
pub(in crate::screens) fn live_engine(
    shell: &Shell,
    id: &'static str,
    composer: EntityId,
    harness: String,
    state: &ConversationState,
    to: ConversationRef,
    cx: &mut Context<Shell>,
) -> Div {
    let harnesses = match &to {
        ConversationRef::Agent(_) => crate::screens::launch_engine::harnesses(&harness),
        ConversationRef::Chat(_) => chats::harnesses(shell, &harness),
    };
    let opens = match &to {
        ConversationRef::Agent(_) => Some(Opens::Agent),
        ConversationRef::Chat(_) => (!chats::is_unused(shell)).then_some(Opens::Chat),
    };
    let chat = matches!(to, ConversationRef::Chat(_));
    let same_session = state.controls.model;
    let engine = Engine {
        id,
        menu: Menu::Model(composer),
        look: Look::Flat,
        harnesses,
        harness: harness.clone(),
        model: state.model.clone().unwrap_or_default(),
        effort: state.effort.clone(),
        models: state.controls.model || chat,
        efforts: state.controls.effort,
        defaults: false,
        opens,
        of_role: None,
        busy: false,
    };
    let pick = move |shell: &mut Shell, pick, window: &mut Window, cx: &mut Context<Shell>| {
        let mut new = SettingsChange::default();
        match pick {
            Pick::Model {
                harness: selected,
                model,
            } if chat && (selected != harness || !same_session) => {
                return chats::change_engine(shell, selected, model, window, cx);
            }
            Pick::Model {
                harness: ref selected,
                ..
            } if selected != &harness => {
                return super::new_agent::with_model(shell, pick, window, cx);
            }
            Pick::Model { model, .. } => new.model = Some(model),
            Pick::Effort(effort) => new.effort = effort,
            Pick::AsAgent => return,
        }
        change(shell, &to, new, window, cx);
    };
    engine_picker::picker(shell, engine, pick, cx)
}

/// Nothing with a single account.
fn account(reader: &Reader, composer: EntityId, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let shell = reader.shell;
    let run = (shell.thread.runs.iter()).find(|run| run.execution == reader.agent.execution)?;
    let agent = run.agents.iter().find(|a| a.id == reader.agent.agent)?;
    let quota = accounts::agent_quota(&shell.open_side().accounts, run, agent)?;
    let work = Work::Run(run.execution.clone());
    let button = account_choice::picker(shell, Menu::Account(composer), &quota, work, cx)?;
    Some(button.into_any_element())
}

/// How full the memory of the agent is: a ring and its number.
fn gauge(state: &ConversationState) -> Option<AnyElement> {
    if !state.controls.context_use {
        return None;
    }
    let gauge = session::context_gauge(&state.context)?;
    let percent = gauge.percent.to_string();
    let title = trf("ui.talk.context", &[("percent", percent.clone())]);
    let ring = ProgressCircle::new("agent-context-ring")
        .value(f32::from(gauge.percent))
        .color(c(theme::TEXT_SUBTLE))
        .accessibility_label(title.clone());
    let view = div()
        .id("agent-context")
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .px_1()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().size(px(ICON)).child(ring))
        .child(format!("{percent}\u{a0}%"));
    let lines = vec![title, gauge.detail.into(), tr("ui.talk.context.full")];
    Some(with_tooltip_lines(view, lines).into_any_element())
}
