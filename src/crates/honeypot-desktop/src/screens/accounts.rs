//! Configuration → Accounts (spec §14): the accounts of each harness, what is left of them, and
//! from which share the app warns. An account is added, named, signed in and out, ordered and
//! removed here. The words are in [`honeypot_view::gauge`] and [`honeypot_view::accounts`].

mod dialogs;

use gpui_kit::*;
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_core::accounts::{AccountView, AccountsView, HarnessAccounts};

use crate::app::{Shell, status_bar};
use crate::screens::gauge as drawn;
use crate::screens::global_settings::{
    page_card, save, save_status, stepper, stepper_row, switch_row, toggle,
};
use crate::screens::sign_in;
use honeypot_ui::components::*;
use honeypot_ui::harness_logo::harness_logo;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts::{self, AccountRow};
use honeypot_view::gauge;
use honeypot_view::viewmodel::TagKind;

pub use dialogs::{Dialog, close_dialog, render_dialog};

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
    let cards: Vec<_> = (view.harnesses.iter())
        .map(|h| harness_card(shell, h, view.warn_from, cx))
        .collect();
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

fn harness_card(
    shell: &Shell,
    harness: &HarnessAccounts,
    warn_from: u8,
    cx: &mut Context<Shell>,
) -> Div {
    let kind = harness.harness;
    let note = accounts::harness_note(harness);
    let several = harness.accounts.len() > 1;
    let rows = accounts::account_rows(harness);
    let rows: Vec<_> = (rows.into_iter().zip(&harness.accounts))
        .map(|(row, view)| account(shell, row, view, several, warn_from, cx))
        .collect();
    let add = (harness.several && harness.external.is_none()).then(|| {
        button_with_icon(
            SharedString::from(format!("account-add-{kind}")),
            AppIcon::Plus,
            tr("ui.accounts.add"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |shell, _, window, cx| dialogs::add(shell, kind, window, cx)))
    });
    let mut view = card()
        .p_4()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(harness_logo(kind, ICON))
                .child(section_label(gauge::harness_name(kind))),
        )
        .children(note.map(muted))
        .children(rows);
    if several && harness.external.is_none() {
        view = view.child(auto_switch(harness, cx));
    }
    view.children(add.map(|add| div().flex().child(add)))
}

fn auto_switch(harness: &HarnessAccounts, cx: &mut Context<Shell>) -> Div {
    let (kind, on) = (harness.harness, harness.auto_switch);
    let id = SharedString::from(format!("account-auto-{kind}"));
    let switch = toggle(id, on, true)
        .aria_label(tr("ui.accounts.auto"))
        .on_click(cx.listener(move |shell, _, window, cx| {
            change(shell, window, cx, move |client| {
                client.set_auto_switch(kind, !on)
            });
        }));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(switch_row(
            "ui.accounts.auto",
            "ui.accounts.auto_help",
            switch,
        ))
        .children(on.then(|| muted(tr("ui.accounts.order_help"))))
}

/// Does one thing to the accounts, then shows them as they are.
fn change(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<AccountsView> + Send + 'static,
) {
    shell.call(window, cx, job, |shell, view, _, cx| {
        shell.store.accounts = view;
        cx.notify();
    });
}

fn account(
    shell: &Shell,
    row: AccountRow,
    view: &AccountView,
    several: bool,
    warn_from: u8,
    cx: &mut Context<Shell>,
) -> Div {
    let out = row.signed_in == Some(false);
    let name = div()
        .min_w_0()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(row.name.clone());
    let default = several && row.is_default;
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(name)
        .children(default.then(|| tag(tr("ui.accounts.default"), TagKind::Info)))
        .children(out.then(|| tag(tr("ui.accounts.signed_out"), TagKind::Info)))
        .child(div().flex_1())
        .child(actions(shell, &row, several, cx));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(head)
        // Nothing to read before somebody signs in.
        .children((!out).then(|| drawn::account_windows(view, warn_from)))
}

/// What can be done with one account.
fn actions(shell: &Shell, row: &AccountRow, several: bool, cx: &mut Context<Shell>) -> Div {
    let id = |what: &str| SharedString::from(format!("account-{what}-{}", row.quota));
    let mut line = div().flex().flex_wrap().items_center().gap_1();
    if row.sign_in {
        let running = shell.sign_in.running.as_deref();
        let here = running == Some(row.quota.as_str());
        let label = if here {
            "ui.accounts.signing_in"
        } else {
            "ui.accounts.sign_in"
        };
        let sign_in = button(id("sign-in"), tr(label), BtnKind::Secondary);
        line = line.child(if running.is_some() {
            disabled(sign_in)
        } else {
            let quota = row.quota.clone();
            sign_in.on_click(cx.listener(move |shell, _, window, cx| {
                sign_in::start(shell, quota.clone(), window, cx);
            }))
        });
    }
    if several && !row.is_default && row.signed_in != Some(false) {
        let quota = row.quota.clone();
        let button = button(
            id("default"),
            tr("ui.accounts.make_default"),
            BtnKind::Ghost,
        );
        line = line.child(
            with_tooltip(button, tr("ui.accounts.make_default_tip")).on_click(cx.listener(
                move |shell, _, window, cx| {
                    let quota = quota.clone();
                    change(shell, window, cx, move |client| {
                        client.set_default_account(&quota)
                    });
                },
            )),
        );
    }
    if several {
        for (what, glyph, label, can, up) in [
            ("up", AppIcon::MoveUp, "ui.accounts.move_up", row.up, true),
            (
                "down",
                AppIcon::MoveDown,
                "ui.accounts.move_down",
                row.down,
                false,
            ),
        ] {
            line = line.child(if can {
                let quota = row.quota.clone();
                icon_button(id(what), glyph, tr(label), IconBtnKind::Ghost).on_click(cx.listener(
                    move |shell, _, window, cx| {
                        let quota = quota.clone();
                        change(shell, window, cx, move |client| {
                            client.move_account(&quota, up)
                        });
                    },
                ))
            } else {
                icon_button_disabled(id(what), glyph, tr(label))
            });
        }
    }
    if !row.machine {
        line = line.child(asks(
            id("rename"),
            AppIcon::Edit,
            "ui.accounts.rename",
            row,
            dialogs::rename,
            cx,
        ));
    }
    if row.sign_out {
        line = line.child(asks(
            id("sign-out"),
            AppIcon::SignOut,
            "ui.accounts.sign_out",
            row,
            dialogs::sign_out,
            cx,
        ));
    }
    if !row.machine {
        line = line.child(asks(
            id("remove"),
            AppIcon::Trash,
            "ui.accounts.remove",
            row,
            dialogs::remove,
            cx,
        ));
    }
    line
}

/// An icon that opens a dialog about an account.
fn asks(
    id: SharedString,
    glyph: AppIcon,
    label: &'static str,
    row: &AccountRow,
    open: fn(&mut Shell, AccountRow, &mut Window, &mut Context<Shell>),
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let row = row.clone();
    icon_button(id, glyph, tr(label), IconBtnKind::Ghost)
        .on_click(cx.listener(move |shell, _, window, cx| open(shell, row.clone(), window, cx)))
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
