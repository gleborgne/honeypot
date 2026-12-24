//! The bar under the header when Claude is signed out: how many agents wait for it, and the way to
//! sign in again without leaving the app.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::{SignInState, SignInStatus};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};

const HARNESS: &str = "claude";

#[derive(Default)]
pub struct SignInBar {
    /// The code the site gives, while a sign-in runs.
    code: Option<Entity<InputState>>,
    /// The human closed the bar; until the next time Claude is signed out.
    hidden: bool,
}

/// `None`: nothing to say.
pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<Div> {
    let status = shell.store.client.sign_in(HARNESS).ok()?;
    let state = status.flow.state;
    let out = status.signed_in == Some(false) && status.can_sign_in;
    let running = state == SignInState::Running;
    if !running {
        shell.sign_in.code = None;
    }
    if !out && !running {
        shell.sign_in.hidden = false;
        return None;
    }
    // Nobody misses a tool that no agent uses.
    if !running && status.waiting_agents == 0 && !used(shell) {
        return None;
    }
    // An agent which waits cannot be forgotten.
    if shell.sign_in.hidden && !running && status.waiting_agents == 0 {
        return None;
    }
    let content = if running {
        in_progress(shell, &status, window, cx)
    } else {
        signed_out(&status, cx)
    };
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .bg(theme::accent_soft())
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .text_size(theme::text_secondary())
            .child(icon(AppIcon::SignIn, ICON))
            .children(content),
    )
}

/// Does an agent of the root folder run on Claude?
fn used(shell: &Shell) -> bool {
    let agents = shell.store.client.agents(None);
    agents.is_ok_and(|agents| {
        agents
            .iter()
            .any(|agent| agent.harness.eq_ignore_ascii_case(HARNESS))
    })
}

fn words(title: SharedString, more: Option<SharedString>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .gap_x_2()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .children(more)
        .into_any_element()
}

fn signed_out(status: &SignInStatus, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let (title, action) = match status.flow.state {
        SignInState::Failed => ("ui.sign_in.failed", "ui.sign_in.retry"),
        SignInState::TimedOut => ("ui.sign_in.timed_out", "ui.sign_in.retry"),
        _ => ("ui.sign_in.out", "ui.sign_in.start"),
    };
    let agents = status.waiting_agents;
    let more = (agents > 0).then(|| trn("ui.sign_in.waiting", agents));
    let start = button("sign-in-start", tr(action), BtnKind::Primary).on_click(cx.listener(
        |shell, _, window, cx| {
            shell.sign_in.hidden = false;
            shell.call(
                window,
                cx,
                |client| client.start_sign_in(HARNESS),
                |_, _, _, _| {},
            );
        },
    ));
    let mut line = vec![words(tr(title), more), start.into_any_element()];
    if agents == 0 {
        let hide = icon_button(
            "sign-in-hide",
            AppIcon::Close,
            tr("ui.sign_in.hide"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.sign_in.hidden = true;
            cx.notify();
        }));
        line.push(hide.into_any_element());
    }
    line
}

fn in_progress(
    shell: &mut Shell,
    status: &SignInStatus,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let code = match &shell.sign_in.code {
        Some(code) => code.clone(),
        None => {
            let code = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.sign_in.code")));
            cx.subscribe_in(
                &code,
                window,
                |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        submit(shell, window, cx);
                    }
                },
            )
            .detach();
            shell.sign_in.code = Some(code.clone());
            code
        }
    };
    let field = div().flex_none().w(px(220.)).child(Input::new(&code));
    let confirm = button("sign-in-submit", tr("ui.sign_in.submit"), BtnKind::Primary)
        .on_click(cx.listener(|shell, _, window, cx| submit(shell, window, cx)));
    let mut line = vec![
        words(
            tr("ui.sign_in.running"),
            Some(tr("ui.sign_in.running.hint")),
        ),
        field.into_any_element(),
        confirm.into_any_element(),
    ];
    // Only a web page: the address comes from another program.
    if let Some(url) = status
        .flow
        .url
        .clone()
        .filter(|u| u.starts_with("https://"))
    {
        let open = icon_button(
            "sign-in-open",
            AppIcon::External,
            tr("ui.sign_in.open"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Err(error) = crate::opener::open_url(&url) {
                shell.store.error = Some(error.into());
            }
            cx.notify();
        }));
        line.push(open.into_any_element());
    }
    let cancel = icon_button(
        "sign-in-cancel",
        AppIcon::Close,
        tr("ui.sign_in.cancel"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, window, cx| {
        shell.call(
            window,
            cx,
            |client| client.cancel_sign_in(HARNESS),
            |_, _, _, _| {},
        );
    }));
    line.push(cancel.into_any_element());
    line
}

fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(input) = shell.sign_in.code.clone() else {
        return;
    };
    let code = input.read(cx).value().trim().to_string();
    if code.is_empty() {
        return;
    }
    shell.call(
        window,
        cx,
        move |client| client.submit_sign_in_code(HARNESS, &code),
        move |_, _, window, cx| input.update(cx, |input, cx| input.set_value("", window, cx)),
    );
}
