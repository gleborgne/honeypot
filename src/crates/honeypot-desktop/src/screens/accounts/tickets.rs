//! The tab of the accounts the tickets are imported from (GitHub, Azure DevOps): test, change,
//! remove. The guide that adds one is in `ticket_guide.rs`. Each change is saved at once.

use gpui_kit::*;
use honeypot_core::TicketAccount;

use super::ticket_guide::{self, Guide};
use crate::app::Shell;
use crate::screens::global_settings::run;
use crate::screens::new_task::ticket_account_label;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::site_logo::site_logo;
use honeypot_ui::theme::{self, c};

#[derive(Default)]
pub struct TicketAccounts {
    /// `None`: not read yet, or see `unknown`.
    all: Option<Vec<TicketAccount>>,
    /// The service is older: it has no tickets.
    unknown: bool,
    pub(super) guide: Option<Guide>,
    busy: bool,
    /// The account the person asked to remove: the row asks before it does.
    removing: Option<String>,
    failed: Option<String>,
    /// The last test: the account and what came of it (`None`: on its way).
    test: Option<(String, Tested)>,
}

pub(super) type Tested = Option<Result<(), String>>;

impl TicketAccounts {
    /// What the last test said of this account. The outer `None`: it was not tested.
    pub(super) fn tested(&self, id: &str) -> Option<&Tested> {
        let test = self.test.as_ref().filter(|(of, _)| of == id);
        test.map(|(_, said)| said)
    }
}

pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let read = |client: &dyn ServiceClient| client.ticket_accounts();
    run(shell, window, cx, read, |shell, result, _, _| {
        let st = &mut shell.accounts_page.tickets;
        match result {
            Ok(all) => {
                st.unknown = all.is_none();
                st.all = all;
                st.failed = None;
            }
            Err(e) => st.failed = Some(e.to_string()),
        }
    });
}

fn remove(shell: &mut Shell, id: String, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.accounts_page.tickets;
    if st.busy {
        return;
    }
    st.busy = true;
    st.failed = None;
    run(
        shell,
        window,
        cx,
        move |client| client.remove_ticket_account(&id),
        |shell, result, window, cx| {
            let st = &mut shell.accounts_page.tickets;
            st.busy = false;
            st.removing = None;
            match result {
                Ok(()) => load(shell, window, cx),
                Err(e) => st.failed = Some(e.to_string()),
            }
        },
    );
    cx.notify();
}

/// Reads its tickets once: a wrong name or a missing sign-in shows at once.
pub(super) fn test(shell: &mut Shell, id: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.accounts_page.tickets.test = Some((id.clone(), None));
    let asked = id.clone();
    run(
        shell,
        window,
        cx,
        move |client| client.tickets(&asked, ""),
        move |shell, result, _, _| {
            // Another test may have started meanwhile.
            if let Some((of, said)) = shell.accounts_page.tickets.test.as_mut()
                && *of == id
            {
                *said = Some(result.map(|_| ()).map_err(|e| e.to_string()));
            }
        },
    );
    cx.notify();
}

pub(super) fn alert(id: &'static str, text: String) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Alert)
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(text)
}

pub(super) fn render(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.accounts_page.tickets;
    if st.unknown {
        return card().p_4().child(muted(tr("ui.tickets.accounts.unknown")));
    }
    let failed = (st.failed.clone()).map(|why| alert("tickets-failed", why));
    let page = div().flex().flex_col().gap_4().children(failed);
    let add = |kind| {
        button_with_icon(
            "tickets-add",
            AppIcon::Plus,
            tr("ui.tickets.accounts.add"),
            kind,
        )
        .on_click(cx.listener(|shell, _, _, cx| ticket_guide::add(shell, cx)))
    };
    let all = match st.all.as_deref() {
        None => return page,
        Some([]) => {
            return page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(icon_colored(AppIcon::Inbox, 28., theme::TEXT_SUBTLE))
                    .child(muted(tr("ui.tickets.accounts.empty")))
                    .child(add(BtnKind::Primary)),
            );
        }
        Some(all) => all,
    };
    let add = div().flex().child(add(BtnKind::Secondary));
    let rows: Vec<_> = (all.iter().enumerate())
        .map(|(n, account)| {
            let line = row(st, account, from(shell, account), cx).px_4().py_3();
            match n {
                0 => line,
                _ => line.border_t_1().border_color(c(theme::BORDER)),
            }
        })
        .collect();
    page.child(card().children(rows)).child(add)
}

/// Where an account nobody typed comes from.
fn from(shell: &Shell, account: &TicketAccount) -> Option<SharedString> {
    let names = account.projects.iter();
    let names: Vec<_> = names.map(|id| shell.store.project_name(id)).collect();
    let said = || {
        trf(
            "ui.tickets.accounts.found",
            &[("projects", names.join(", "))],
        )
    };
    account.found.then(said)
}

fn row(
    st: &TicketAccounts,
    account: &TicketAccount,
    from: Option<SharedString>,
    cx: &mut Context<Shell>,
) -> Div {
    let name = ticket_account_label(account);
    if st.removing.as_ref() == Some(&account.id) {
        return confirm(name, account.id.clone(), st.busy, cx);
    }
    let action = |what: &str, icon, label: &'static str, kind| {
        icon_button(
            SharedString::from(format!("tickets-{what}-{}", account.id)),
            icon,
            tr(label),
            kind,
        )
        .aria_label(format!("{} {name}", tr(label)))
    };
    let (tested, changed, removed) = (account.id.clone(), account.clone(), account.id.clone());
    let check = action(
        "test",
        AppIcon::Refresh,
        "ui.tickets.accounts.check",
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, window, cx| test(shell, tested.clone(), window, cx)));
    let change = action(
        "edit",
        AppIcon::Edit,
        "ui.tickets.accounts.edit",
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        ticket_guide::edit(shell, &changed, window, cx);
    }));
    let remove = action(
        "remove",
        AppIcon::Trash,
        "ui.tickets.accounts.remove",
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.accounts_page.tickets.removing = Some(removed.clone());
        cx.notify();
    }));
    let said = st.tested(&account.id).map(|said| match said {
        None => muted(tr("ui.tickets.accounts.checking")).into_any_element(),
        Some(Ok(())) => muted(tr("ui.tickets.accounts.works"))
            .text_color(c(theme::SUCCESS_TEXT))
            .into_any_element(),
        Some(Err(why)) => alert("tickets-test-failed", why.clone()).into_any_element(),
    });
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(site_logo(account.site, 20.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(name.clone()))
                .children(from.map(muted))
                .children(said),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .gap_1()
                .child(check)
                .child(change)
                .child(remove),
        )
}

/// "Remove this account?", in the place of its row.
fn confirm(name: impl std::fmt::Display, id: String, busy: bool, cx: &mut Context<Shell>) -> Div {
    let keep = button(
        "tickets-keep",
        tr("ui.tickets.accounts.keep"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.accounts_page.tickets.removing = None;
        cx.notify();
    }));
    let remove_it = button(
        "tickets-remove-confirm",
        tr("ui.tickets.accounts.remove_confirm"),
        BtnKind::Danger,
    );
    let remove_it = if busy {
        disabled(remove_it)
    } else {
        remove_it.on_click(
            cx.listener(move |shell, _, window, cx| remove(shell, id.clone(), window, cx)),
        )
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w(px(200.)).child(trf(
            "ui.tickets.accounts.remove_ask",
            &[("name", name.to_string())],
        )))
        .child(keep)
        .child(remove_it)
}
