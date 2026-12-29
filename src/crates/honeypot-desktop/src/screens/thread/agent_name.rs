//! The name of an agent, changed in place: in its row of the list, or at the top of its page.
//! Enter or a click elsewhere keeps it, Esc drops it.

use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::AgentRef;

use super::reload;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::thread as model;

/// Where the pencil was pressed: the box opens there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    List,
    Page,
}

/// The name being written.
pub(super) struct Naming {
    agent: AgentRef,
    spot: Spot,
    input: Entity<InputState>,
}

pub(super) fn start(
    shell: &mut Shell,
    agent: &AgentRef,
    spot: Spot,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = model::agent_title(&shell.thread.runs, agent);
    let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
    cx.subscribe_in(
        &input,
        window,
        |shell: &mut Shell, input, event: &InputEvent, window, cx| {
            let ends = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
            if ends && is_written(shell, input) {
                keep(shell, window, cx);
            }
        },
    )
    .detach();
    input.update(cx, |input, cx| input.focus(window, cx));
    shell.thread.naming = Some(Naming {
        agent: agent.clone(),
        spot,
        input,
    });
    cx.notify();
}

fn is_written(shell: &Shell, input: &Entity<InputState>) -> bool {
    (shell.thread.naming.as_ref()).is_some_and(|naming| naming.input == *input)
}

/// An empty name is a change of mind.
fn keep(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(Naming { agent, input, .. }) = shell.thread.naming.take() else {
        return;
    };
    cx.notify();
    let name = input.read(cx).value().trim().to_owned();
    if name.is_empty() || name == model::agent_title(&shell.thread.runs, &agent) {
        return;
    }
    shell.call_to(
        shell.open_machine(),
        window,
        cx,
        move |client| client.rename_agent(&agent, &name),
        |shell, (), _, cx| {
            reload(shell);
            cx.notify();
        },
    );
}

/// The box, while the name of `agent` is being written here.
pub(super) fn field(
    shell: &Shell,
    agent: &AgentRef,
    spot: Spot,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let naming = shell.thread.naming.as_ref()?;
    if naming.spot != spot || naming.agent != *agent {
        return None;
    }
    let field = div()
        .id("agent-name")
        .flex_1()
        .min_w_0()
        // The row under it opens the conversation.
        .on_click(|_, _, cx| cx.stop_propagation())
        .on_action(cx.listener(|shell, _: &Escape, _, cx| {
            shell.thread.naming = None;
            cx.notify();
        }))
        .child(Input::new(&naming.input).aria_label(tr("ui.thread.agents.name")));
    Some(field)
}

/// The pencil.
pub(super) fn pencil(
    agent: &AgentRef,
    spot: Spot,
    size: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = SharedString::from(format!(
        "rename-{spot:?}-{}-{}",
        agent.execution, agent.agent
    ));
    let agent = agent.clone();
    square_button(
        id,
        AppIcon::Edit,
        vec![tr("ui.thread.agents.rename")],
        SquareKind::Ghost,
    )
    .size(px(size))
    .on_click(cx.listener(move |shell, _, window, cx| {
        cx.stop_propagation();
        start(shell, &agent, spot, window, cx);
    }))
}
