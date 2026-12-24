//! The bar under the header when an account is signed out: how many agents wait for it, and the way
//! to sign in without leaving the app. The harness signs in itself; the bar only starts its command
//! and gives it the code of its site. Which account it speaks of is in [`honeypot_view::accounts`].

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::{SignInState, SignInStatus};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts::{self, SignInAsk};

#[derive(Default)]
pub struct SignInBar {
    /// The code the site gives, while a sign-in runs.
    code: Option<Entity<InputState>>,
    /// The account whose bar the human closed; until it is signed in again.
    hidden: Option<String>,
    /// The account whose sign-in runs.
    pub running: Option<String>,
}

/// Starts the sign-in command of the harness, which opens the browser.
pub fn start(shell: &mut Shell, quota: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.sign_in.hidden = None;
    shell.call(
        window,
        cx,
        move |client| client.start_sign_in(&quota),
        |_, _, _, _| {},
    );
}

/// `None`: nothing to say.
pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> Option<Div> {
    let client = shell.store.client.clone();
    let mut seen = Vec::new();
    for ask in accounts::sign_in_asks(&shell.store.accounts, used(shell)) {
        let Ok(status) = client.sign_in(&ask.quota) else {
            continue;
        };
        let hidden = shell.sign_in.hidden.as_deref() == Some(ask.quota.as_str());
        if hidden && status.signed_in == Some(true) {
            shell.sign_in.hidden = None;
        }
        seen.push((ask, status));
    }
    let shown = accounts::sign_in_bar(seen, shell.sign_in.hidden.as_deref());
    let running = shown
        .as_ref()
        .is_some_and(|(_, status)| status.flow.state == SignInState::Running);
    let quota = shown.as_ref().map(|(ask, _)| ask.quota.clone());
    let quota = quota.filter(|_| running);
    if shell.sign_in.running != quota {
        // The code of another account does not serve this one.
        shell.sign_in.code = None;
        shell.sign_in.running = quota;
    }
    let (ask, status) = shown?;
    let content = if running {
        in_progress(shell, &ask, &status, window, cx)
    } else {
        signed_out(&ask, &status, cx)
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
            .any(|agent| agent.harness.eq_ignore_ascii_case("claude"))
    })
}

fn words(title: SharedString, more: Option<SharedString>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .flex_1()
        .min_w_0()
        .gap_x_2()
        .child(
            div()
                .max_w_full()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .children(more.map(|more| div().max_w_full().child(more)))
        .into_any_element()
}

fn signed_out(ask: &SignInAsk, status: &SignInStatus, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let (title, action) = match status.flow.state {
        SignInState::Failed => ("ui.sign_in.failed", "ui.sign_in.retry"),
        SignInState::TimedOut => ("ui.sign_in.timed_out", "ui.sign_in.retry"),
        _ => ("ui.sign_in.out", "ui.sign_in.start"),
    };
    let agents = status.waiting_agents;
    let more = (agents > 0).then(|| trn("ui.sign_in.waiting", agents));
    let quota = ask.quota.clone();
    let start = button("sign-in-start", tr(action), BtnKind::Primary)
        .on_click(cx.listener(move |shell, _, window, cx| start(shell, quota.clone(), window, cx)));
    let title = trf(title, &[("name", ask.name.clone())]);
    let mut line = vec![words(title, more), start.into_any_element()];
    if agents == 0 {
        let quota = ask.quota.clone();
        let hide = icon_button(
            "sign-in-hide",
            AppIcon::Close,
            tr("ui.sign_in.hide"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.sign_in.hidden = Some(quota.clone());
            cx.notify();
        }));
        line.push(hide.into_any_element());
    }
    line
}

fn in_progress(
    shell: &mut Shell,
    ask: &SignInAsk,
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
    let field = div().w(px(220.)).min_w(px(100.)).child(Input::new(&code));
    let confirm = button("sign-in-submit", tr("ui.sign_in.submit"), BtnKind::Primary)
        .on_click(cx.listener(|shell, _, window, cx| submit(shell, window, cx)));
    let mut line = vec![
        words(
            trf("ui.sign_in.running", &[("name", ask.name.clone())]),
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
    let quota = ask.quota.clone();
    let cancel = icon_button(
        "sign-in-cancel",
        AppIcon::Close,
        tr("ui.sign_in.cancel"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        let quota = quota.clone();
        shell.call(
            window,
            cx,
            move |client| client.cancel_sign_in(&quota),
            |_, _, _, _| {},
        );
    }));
    line.push(cancel.into_any_element());
    line
}

fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let bar = &shell.sign_in;
    let (Some(input), Some(quota)) = (bar.code.clone(), bar.running.clone()) else {
        return;
    };
    let code = input.read(cx).value().trim().to_string();
    if code.is_empty() {
        return;
    }
    shell.call(
        window,
        cx,
        move |client| client.submit_sign_in_code(&quota, &code),
        move |_, _, window, cx| input.update(cx, |input, cx| input.set_value("", window, cx)),
    );
}
