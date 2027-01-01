//! Configuration → Accounts (spec §14): the accounts of each harness, what is left of them, and
//! from which share the app warns. An account is added, named, signed in and out, ordered and
//! removed here. A second tab holds the accounts the tickets are read with (§8). The words are in [`honeypot_view::gauge`] and [`honeypot_view::accounts`].

mod dialogs;
mod ticket_guide;
mod tickets;

use gpui_kit::*;
use honeypot_client::{ClientResult, ServiceClient};
use honeypot_core::accounts::{AccountView, AccountsView, HarnessAccounts};

use crate::app::{Route, Shell, status_bar};
use crate::screens::gauge as drawn;
use crate::screens::global_settings::{
    can_step, page_card, save, save_status, setting_row, stepper, toggle,
};
use crate::screens::{config_page, sign_in};
use honeypot_ui::components::*;
use honeypot_ui::harness_logo::harness_logo;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::accounts::{self, AccountRow};
use honeypot_view::gauge;
use honeypot_view::viewmodel::TagKind;

pub use dialogs::Dialog;
pub use tickets::load as load_tickets;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    /// What the agents work with.
    #[default]
    Agents,
    /// Where the tickets come from.
    Tickets,
}

#[derive(Default)]
pub struct PageState {
    tab: Tab,
    tickets: tickets::TicketAccounts,
}

/// Goes to the page, on this tab.
pub fn show(shell: &mut Shell, tab: Tab, window: &mut Window, cx: &mut Context<Shell>) {
    shell.accounts_page.tab = tab;
    shell.go(Route::Accounts, window, cx);
    cx.notify();
}

pub fn render_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    dialogs::render_dialog(shell, cx).or_else(|| ticket_guide::render(shell, cx))
}

/// Esc.
pub fn close_dialog(shell: &mut Shell) -> bool {
    dialogs::close_dialog(shell) || ticket_guide::close(shell)
}

/// The threshold moves by this many percents.
const STEP: u8 = 5;

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let tab = shell.accounts_page.tab;
    let (lead, status, refresh) = match tab {
        Tab::Agents => (
            "ui.accounts.subtitle",
            save_status(shell),
            Some(status_bar::refresh_button(shell, "accounts-refresh", cx).into_any_element()),
        ),
        Tab::Tickets => ("ui.tickets.accounts.help", None, None),
    };
    let tabs = segmented(
        "accounts-tab",
        tab,
        &[
            (Tab::Agents, AppIcon::Agent, tr("ui.accounts.tab.agents")),
            (Tab::Tickets, AppIcon::Inbox, tr("ui.accounts.tab.tickets")),
        ],
        cx,
        |shell, tab, _, cx| {
            shell.accounts_page.tab = tab;
            cx.notify();
        },
    );
    let title = tr("ui.accounts.title");
    let page = config_page::page()
        .child(config_page::head(title, Some(tr(lead)), status, refresh))
        .child(div().flex().child(tabs));
    let body = div().flex().flex_col().gap_4();
    let body = match tab {
        Tab::Agents => agents(shell, body, cx),
        Tab::Tickets => body.child(tickets::render(shell, cx)),
    };
    let shows = std::mem::discriminant(&tab);
    let body = (shell.veils).turning("accounts-shows", shows, theme::BG, body);
    config_page::scroller("accounts", page.child(body))
}

fn agents(shell: &Shell, mut page: Div, cx: &mut Context<Shell>) -> Div {
    let view = shell.store.accounts.clone();
    if view.harnesses.is_empty() {
        page = page.child(empty_state_icon(AppIcon::Accounts, tr("ui.accounts.empty")));
    }
    let cards: Vec<_> = (view.harnesses.iter())
        .map(|h| harness_card(shell, h, view.warn_from, cx))
        .collect();
    page.children(cards).children(warning_card(shell, cx))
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
    let switch = toggle(id, tr("ui.accounts.auto"), on, true).on_click(cx.listener(
        move |shell, _, window, cx| {
            change(shell, window, cx, move |client| {
                client.set_auto_switch(kind, !on)
            });
        },
    ));
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(setting_row(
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
        let words = vec![
            tr("ui.accounts.make_default"),
            tr("ui.accounts.make_default_tip"),
        ];
        let button = icon_button_lines(
            id("default"),
            AppIcon::MakeDefault,
            words,
            IconBtnKind::Ghost,
        );
        line = line.child(button.on_click(cx.listener(move |shell, _, window, cx| {
            let quota = quota.clone();
            change(shell, window, cx, move |client| {
                client.set_default_account(&quota)
            });
        })));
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
    // Red under the pointer, like every other bin.
    let kind = match glyph {
        AppIcon::Trash => IconBtnKind::Danger,
        _ => IconBtnKind::Ghost,
    };
    icon_button(id, glyph, tr(label), kind)
        .on_click(cx.listener(move |shell, _, window, cx| open(shell, row.clone(), window, cx)))
}

/// `None` until the settings of the machine are read.
fn warning_card(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let from = shell.global.view.as_ref()?.settings.limits_warn_from;
    let less = from.saturating_sub(STEP).max(STEP);
    let more = from.saturating_add(STEP).min(100);
    Some(page_card("ui.accounts.warning").child(setting_row(
        "ui.accounts.warn_from",
        "ui.accounts.warn_from_help",
        stepper(
            "limits-warn-from",
            tr("ui.accounts.warn_from"),
            trn("ui.gauge.percent", from),
            can_step(!shell.global.saving(), from.into(), (STEP.into(), 100)),
            move |shell, up, window, cx| {
                let to = if up { more } else { less };
                save(shell, window, cx, move |s| s.limits_warn_from = to)
            },
            cx,
        ),
    )))
}
