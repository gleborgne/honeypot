//! The coding agents of this computer, one row each: ready, to sign in, or to install. The work
//! itself is in `tool_setup.rs`; its stages show under the row.

use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::{error_line, mono_meta};
use crate::app::Shell;
use crate::harness_check::{self, KNOWN};
use crate::tool_setup::{self, Stage};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::guide::{Readiness, readiness};

/// Agents always shown; the others wait behind one line, unless they work here.
const MAIN: usize = 3;

/// How a stage of the setup stands.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Done,
    Now,
    Next,
}

pub(super) fn state(harness: &str) -> Option<Readiness> {
    let health = harness_check::health()?;
    let found = health.iter().find(|h| h.harness == harness);
    Some(found.map_or(Readiness::Missing, readiness))
}

pub(super) fn rows(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let all_open = shell.startup.agents.others_open;
    let (shown, hidden): (Vec<_>, Vec<_>) = KNOWN.into_iter().enumerate().partition(|(i, h)| {
        *i < MAIN
            || all_open
            || tool_setup::stage(h).is_some()
            || matches!(state(h), Some(Readiness::Ready | Readiness::SignedOut))
    });
    let mut list = card();
    for (place, (_, harness)) in shown.into_iter().enumerate() {
        let row = row(shell, harness, cx);
        list = list.child(if place > 0 {
            row.border_t_1().border_color(c(theme::BORDER))
        } else {
            row
        });
    }
    let others = (!hidden.is_empty()).then(|| {
        let names: Vec<&str> = hidden
            .iter()
            .map(|(_, h)| harness_check::label(h))
            .collect();
        button_with_icon(
            "guide-others",
            AppIcon::ChevronDown,
            trf("ui.guide.agents.others", &[("names", names.join(", "))]),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.startup.agents.others_open = true;
            cx.notify();
        }))
    });
    let again = icon_button(
        "guide-check-again",
        AppIcon::Refresh,
        tr("ui.guide.agents.check_again"),
        IconBtnKind::Ghost,
    );
    let again = if harness_check::checking() {
        disabled(again)
    } else {
        again.on_click(cx.listener(|_, _, _, cx| {
            harness_check::recheck();
            cx.notify();
        }))
    };
    div().flex().flex_col().gap_1().child(list).child(
        div()
            .flex()
            .items_center()
            .children(others)
            .child(div().flex_1())
            .child(again),
    )
}

fn row(shell: &Shell, harness: &'static str, cx: &mut Context<Shell>) -> Div {
    let state = state(harness);
    let stage = tool_setup::stage(harness);
    let running = stage.as_ref().is_some_and(Stage::is_running);
    let mark = match state {
        None => div().child(spinner(SharedString::from(format!("look-{harness}")))),
        _ if running => div().child(spinner(SharedString::from(format!("setup-{harness}")))),
        Some(Readiness::Ready) => div().child(icon_colored(AppIcon::Check, 18., theme::SUCCESS)),
        Some(_) => div().child(
            div()
                .size(px(10.))
                .rounded_full()
                .border_1()
                .border_color(c(theme::PLACEHOLDER)),
        ),
    };
    let status = match (&stage, state) {
        (Some(Stage::Installing), _) => tr("ui.guide.agents.installing"),
        (Some(Stage::SigningIn { .. }), _) => tr("ui.guide.agents.signing_in"),
        (_, None) => tr("ui.guide.agents.looking"),
        (_, Some(Readiness::Ready)) => tr("ui.guide.agents.ready"),
        (_, Some(Readiness::SignedOut)) => tr("ui.guide.agents.signed_out"),
        (_, Some(Readiness::Missing)) => tr("ui.guide.agents.missing"),
    };
    let id = |what: &str| SharedString::from(format!("guide-{what}-{harness}"));
    let action = match (&stage, state) {
        _ if running => Some(
            button(id("cancel"), tr("ui.guide.agents.cancel"), BtnKind::Ghost).on_click(
                cx.listener(move |_, _, _, cx| {
                    tool_setup::cancel(harness);
                    cx.notify();
                }),
            ),
        ),
        (_, Some(Readiness::SignedOut)) if tool_setup::can_sign_in(harness) => Some(
            button_with_icon(
                id("sign-in"),
                AppIcon::SignIn,
                tr("ui.guide.agents.sign_in"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                tool_setup::sign_in(harness);
                cx.notify();
            })),
        ),
        (_, Some(Readiness::Missing)) if tool_setup::can_install(harness) => Some(
            button_with_icon(
                id("install"),
                AppIcon::Export,
                tr("ui.guide.agents.install"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                tool_setup::install(harness);
                cx.notify();
            })),
        ),
        _ => None,
    };
    let line = div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(56.))
        .px_4()
        .child(
            div()
                .flex()
                .flex_none()
                .justify_center()
                .w(px(18.))
                .child(mark),
        )
        .child(
            div()
                .flex_none()
                .w(px(104.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(harness_check::label(harness).to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(status),
        )
        .children(action);
    div()
        .flex()
        .flex_col()
        .child(line)
        .children(under(shell, harness, state, stage, cx))
}

/// What to do, or what went wrong, under the row of the agent.
fn under(
    shell: &Shell,
    harness: &'static str,
    state: Option<Readiness>,
    stage: Option<Stage>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let block = div().flex().flex_col().gap_3().pl(px(46.)).pr_4().pb_4();
    let by_hand = |block: Div| {
        let command = harness_check::install_command(harness)?;
        Some(
            block
                .child(muted(tr("ui.guide.agents.by_hand")))
                .child(mono_block(command.to_owned())),
        )
    };
    match stage {
        None => match state {
            Some(Readiness::Missing) if !tool_setup::can_install(harness) => by_hand(block),
            Some(Readiness::SignedOut) if !tool_setup::can_sign_in(harness) => {
                Some(block.child(muted(trf(
                    "ui.guide.agents.sign_in_by_hand",
                    &[("name", harness_check::label(harness).to_owned())],
                ))))
            }
            _ => None,
        },
        Some(Stage::InstallFailed(why)) => {
            let mut said = block.child(error_line(tr("ui.guide.agents.install_failed")));
            if !why.trim().is_empty() {
                said = said.child(mono_meta(why.trim().to_owned()));
            }
            by_hand(said)
        }
        Some(Stage::SignInFailed) => {
            Some(block.child(error_line(tr("ui.guide.agents.sign_in_failed"))))
        }
        Some(Stage::Installing) => Some(
            block
                .child(part(1, Mark::Now, tr("ui.guide.sign_in.install"), None))
                .child(part(2, Mark::Next, tr("ui.guide.agents.sign_in"), None)),
        ),
        Some(Stage::SigningIn { url, needs_code }) => {
            Some(signing_in(shell, harness, block, url, needs_code, cx))
        }
    }
}

fn signing_in(
    shell: &Shell,
    harness: &'static str,
    block: Div,
    url: Option<String>,
    needs_code: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let open = url.map(|url| {
        div().flex().child(
            button_with_icon(
                "guide-open-page",
                AppIcon::External,
                tr("ui.guide.sign_in.open"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                if let Err(error) = crate::opener::open_url(&url) {
                    shell.store.error = Some(error.into());
                    cx.notify();
                }
            })),
        )
    });
    let page = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(muted(tr(if harness == "claude" {
            "ui.guide.sign_in.claude"
        } else {
            "ui.guide.sign_in.codex"
        })))
        .children(open);
    let block = block
        .child(part(1, Mark::Done, tr("ui.guide.sign_in.install"), None))
        .child(part(
            2,
            Mark::Now,
            tr("ui.guide.agents.sign_in"),
            Some(page),
        ));
    if !needs_code {
        return block;
    }
    let empty = shell.startup.code.read(cx).value().trim().is_empty();
    let send = button(
        "guide-code",
        tr("ui.guide.sign_in.finish"),
        BtnKind::Primary,
    );
    let send = if empty {
        disabled(send)
    } else {
        send.on_click(cx.listener(move |shell, _, window, cx| {
            let code = shell.startup.code.read(cx).value().trim().to_owned();
            tool_setup::submit_code(harness, code);
            crate::screens::project_form::set_text(&shell.startup.code, "", window, cx);
            cx.notify();
        }))
    };
    let code = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(muted(tr("ui.guide.sign_in.code_help")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .max_w(px(420.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme::mono())
                        .child(Input::new(&shell.startup.code)),
                )
                .child(send),
        );
    block.child(part(3, Mark::Now, tr("ui.guide.sign_in.paste"), Some(code)))
}

/// One part of a setup: its number, its name, and what to do.
fn part(number: usize, mark: Mark, name: SharedString, body: Option<Div>) -> Div {
    let badge = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded_full()
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD);
    let badge = match mark {
        Mark::Done => badge
            .bg(c(theme::SUCCESS_BG))
            .text_color(c(theme::SUCCESS_TEXT))
            .child(icon(AppIcon::Check, ICON_SMALL)),
        Mark::Now => badge
            .bg(c(theme::TEXT))
            .text_color(c(theme::SURFACE))
            .child(number.to_string()),
        Mark::Next => badge
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(number.to_string()),
    };
    div().flex().items_start().gap_3().child(badge).child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(div().font_weight(FontWeight::MEDIUM).child(name))
            .children(body),
    )
}
