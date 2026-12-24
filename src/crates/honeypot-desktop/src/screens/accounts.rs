//! Configuration → Accounts (spec §14): the accounts of each harness, what is left of them, and
//! from which share the app warns. The words are in [`honeypot_view::gauge`].

use gpui_kit::*;
use honeypot_core::accounts::{AccountView, HarnessAccounts};

use crate::app::{Shell, status_bar};
use crate::screens::gauge as drawn;
use crate::screens::global_settings::{page_card, save, save_status, stepper, stepper_row};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme;
use honeypot_view::gauge;

/// The threshold moves by this many percents.
const STEP: u8 = 5;

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let view = shell.store.accounts.clone();
    let title = div()
        .flex()
        .items_center()
        .gap_3()
        .child(page_title(tr("ui.accounts.title")))
        .children(save_status(shell))
        .child(div().flex_1())
        .child(status_bar::refresh_button(shell, "accounts-refresh", cx));
    let mut page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(title)
        .child(muted(tr("ui.accounts.subtitle")));
    if view.harnesses.is_empty() {
        page = page.child(empty_state_icon(AppIcon::Accounts, tr("ui.accounts.empty")));
    }
    let cards = view
        .harnesses
        .iter()
        .map(|h| harness_card(h, view.warn_from));
    page = page.children(cards).children(warning_card(shell, cx));
    div()
        .id("accounts")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

fn harness_card(harness: &HarnessAccounts, warn_from: u8) -> Div {
    let accounts = harness.accounts.iter().map(|a| account(a, warn_from));
    card()
        .p_4()
        .gap_4()
        .child(section_label_icon(
            gauge::harness_icon(harness.harness),
            gauge::harness_name(harness.harness),
        ))
        .children(accounts)
}

fn account(account: &AccountView, warn_from: u8) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(gauge::account_name(account)),
        )
        .child(drawn::account_windows(account, warn_from))
}

/// `None` until the settings of the machine are read.
fn warning_card(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let from = shell.global.view.as_ref()?.settings.limits_warn_from;
    let set = move |to: u8| {
        move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            save(shell, window, cx, move |s| s.limits_warn_from = to)
        }
    };
    let less = from.saturating_sub(STEP).max(STEP);
    let more = from.saturating_add(STEP).min(100);
    Some(
        page_card("ui.accounts.warning")
            .text_size(theme::text_body())
            .child(stepper_row(
                "ui.accounts.warn_from",
                "ui.accounts.warn_from_help",
                stepper(
                    "limits-warn-from",
                    trn("ui.gauge.percent", from),
                    !shell.global.saving(),
                    set(less),
                    set(more),
                    cx,
                ),
            )),
    )
}
