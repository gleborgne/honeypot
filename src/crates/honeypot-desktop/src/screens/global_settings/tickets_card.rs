//! The accounts the tickets are imported from (GitHub, Azure DevOps): add, change, test, remove.
//! Each change is saved at once.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{TicketAccount, TicketAccountDraft};

use super::controls::page_card;
use super::requests::run;
use crate::app::Shell;
use crate::screens::new_task::ticket_account_label;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

#[derive(Default)]
pub(super) struct TicketAccounts {
    /// `None`: not read yet, or see `unknown`.
    all: Option<Vec<TicketAccount>>,
    /// The service is older: it has no tickets.
    unknown: bool,
    form: Option<Form>,
    busy: bool,
    /// The account the person asked to remove: the row asks before it does.
    removing: Option<String>,
    failed: Option<String>,
    /// The last test: the account and what came of it (`None`: on its way).
    test: Option<(String, Option<Result<(), String>>)>,
}

struct Form {
    /// The account to change; `None`: a new one.
    id: Option<String>,
    address: Entity<InputState>,
    login: Entity<InputState>,
}

pub(super) fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let read = |client: &dyn ServiceClient| client.ticket_accounts();
    run(shell, window, cx, read, |shell, result, _, _| {
        let st = &mut shell.global.tickets;
        match result {
            Ok(all) => {
                st.unknown = all.is_none();
                st.all = all;
            }
            Err(e) => st.failed = Some(e.to_string()),
        }
    });
}

fn edit(
    shell: &mut Shell,
    account: Option<&TicketAccount>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let mut field = |hint: &'static str, value: String| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(hint))
                .default_value(value)
        });
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    submit(shell, window, cx);
                }
            },
        )
        .detach();
        input
    };
    let address = account.map(|a| a.name().to_owned()).unwrap_or_default();
    let login = account.and_then(|a| a.login.clone()).unwrap_or_default();
    let address = field("ui.tickets.accounts.address_hint", address);
    let login = field("ui.tickets.accounts.login_hint", login);
    address.update(cx, |input, cx| input.focus(window, cx));
    let st = &mut shell.global.tickets;
    st.failed = None;
    st.form = Some(Form {
        id: account.map(|a| a.id.clone()),
        address,
        login,
    });
    cx.notify();
}

/// Saves the form, then tests the account: a wrong name shows at once.
fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.global.tickets;
    let Some(form) = st.form.as_ref().filter(|_| !st.busy) else {
        return;
    };
    let id = form.id.clone();
    let login = form.login.read(cx).value().trim().to_owned();
    let draft = TicketAccountDraft {
        address: form.address.read(cx).value().trim().to_owned(),
        login: (!login.is_empty()).then_some(login),
    };
    st.busy = true;
    st.failed = None;
    run(
        shell,
        window,
        cx,
        move |client| client.save_ticket_account(id.as_deref(), &draft),
        |shell, result, window, cx| {
            let st = &mut shell.global.tickets;
            st.busy = false;
            match result {
                Ok(account) => {
                    st.form = None;
                    load(shell, window, cx);
                    test(shell, account.id, window, cx);
                }
                Err(e) => st.failed = Some(e.to_string()),
            }
        },
    );
    cx.notify();
}

fn remove(shell: &mut Shell, id: String, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.global.tickets;
    if st.busy {
        return;
    }
    st.busy = true;
    st.removing = None;
    st.failed = None;
    run(
        shell,
        window,
        cx,
        move |client| client.remove_ticket_account(&id),
        |shell, result, window, cx| {
            shell.global.tickets.busy = false;
            if let Err(e) = result {
                shell.global.tickets.failed = Some(e.to_string());
            }
            load(shell, window, cx);
        },
    );
    cx.notify();
}

fn test(shell: &mut Shell, id: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.global.tickets.test = Some((id.clone(), None));
    let asked = id.clone();
    run(
        shell,
        window,
        cx,
        move |client| client.tickets(&asked, ""),
        move |shell, result, _, _| {
            // Another test may have started meanwhile.
            if let Some((of, said)) = shell.global.tickets.test.as_mut()
                && *of == id
            {
                *said = Some(result.map(|_| ()).map_err(|e| e.to_string()));
            }
        },
    );
    cx.notify();
}

fn alert(id: &'static str, text: String) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Alert)
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(text)
}

pub(super) fn tickets_card(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.global.tickets;
    let card = page_card("ui.tickets.accounts.title").child(muted(tr("ui.tickets.accounts.help")));
    if st.unknown {
        return card.child(muted(tr("ui.tickets.accounts.unknown")));
    }
    let rows = st.all.iter().flatten().map(|account| {
        let from = account.found.then(|| {
            let names = account.projects.iter();
            let names: Vec<_> = names.map(|id| shell.store.project_name(id)).collect();
            trf(
                "ui.tickets.accounts.found",
                &[("projects", names.join(", "))],
            )
        });
        row(st, account, from, cx)
    });
    let card = card
        .children(rows)
        .children(st.failed.clone().map(|why| alert("tickets-failed", why)));
    match &st.form {
        Some(form) => card.child(fields(form, st.busy, cx)),
        None => card.child(
            div().flex().child(
                button_with_icon(
                    "tickets-add",
                    AppIcon::Plus,
                    tr("ui.tickets.accounts.add"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|shell, _, window, cx| edit(shell, None, window, cx))),
            ),
        ),
    }
}

/// `from`: where an account nobody typed comes from.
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
    .on_click(cx.listener(move |shell, _, window, cx| edit(shell, Some(&changed), window, cx)));
    let remove = action(
        "remove",
        AppIcon::Trash,
        "ui.tickets.accounts.remove",
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.global.tickets.removing = Some(removed.clone());
        cx.notify();
    }));
    let said = st.test.as_ref().filter(|(id, _)| *id == account.id);
    let said = said.map(|(_, said)| match said {
        None => muted(tr("ui.tickets.accounts.checking")).into_any_element(),
        Some(Ok(())) => muted(tr("ui.tickets.accounts.works"))
            .text_color(c(theme::SUCCESS_TEXT))
            .into_any_element(),
        Some(Err(why)) => alert("tickets-test-failed", why.clone()).into_any_element(),
    });
    div()
        .flex()
        .items_center()
        .gap_2()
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
        .child(check)
        .child(change)
        .child(remove)
}

/// "Remove this account?", in the place of its row.
fn confirm(name: impl std::fmt::Display, id: String, busy: bool, cx: &mut Context<Shell>) -> Div {
    let keep = button(
        "tickets-keep",
        tr("ui.tickets.accounts.keep"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.global.tickets.removing = None;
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

fn fields(form: &Form, busy: bool, cx: &mut Context<Shell>) -> Div {
    let field = |label: &'static str, input: &Entity<InputState>| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label(tr(label)))
            .child(Input::new(input).aria_label(tr(label)))
    };
    let save = button_with_icon(
        "tickets-save",
        AppIcon::Save,
        tr("ui.tickets.accounts.save"),
        BtnKind::Primary,
    );
    let save = if busy {
        disabled_primary(save)
    } else {
        save.on_click(cx.listener(|shell, _, window, cx| submit(shell, window, cx)))
    };
    let cancel = button(
        "tickets-cancel",
        tr("ui.tickets.accounts.cancel"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.global.tickets.form = None;
        shell.global.tickets.failed = None;
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(field("ui.tickets.accounts.address", &form.address))
        .child(field("ui.tickets.accounts.login", &form.login))
        .child(div().flex().justify_end().gap_2().child(cancel).child(save))
}
