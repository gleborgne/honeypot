//! The guide that adds an account of tickets, one question at a time: which site, how to connect
//! to it and what to read there, then whether it works. It changes an account too, from its second
//! step. The words of each site are in [`honeypot_view::ticket_accounts`].

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{TicketAccount, TicketAccountDraft, TicketSite};

use super::tickets::{alert, load, test};
use crate::app::Shell;
use crate::screens::global_settings::run;
use crate::screens::new_task::ticket_account_label;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::site_logo::site_logo;
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones;
use honeypot_view::ticket_accounts::{SITES, address_problem, guide};

pub(super) struct Guide {
    step: Step,
    /// The account is being saved.
    busy: bool,
    failed: Option<String>,
    /// The command copied last.
    copied: Option<&'static str>,
}

enum Step {
    Site,
    Place(Place),
    /// It is saved: what its test says.
    Test(TicketAccount),
}

struct Place {
    /// The account to change; `None`: a new one.
    id: Option<String>,
    site: TicketSite,
    address: Entity<InputState>,
    login: Entity<InputState>,
}

fn go_to(shell: &mut Shell, step: Step, cx: &mut Context<Shell>) {
    shell.accounts_page.tickets.guide = Some(Guide {
        step,
        busy: false,
        failed: None,
        copied: None,
    });
    cx.notify();
}

pub(super) fn add(shell: &mut Shell, cx: &mut Context<Shell>) {
    go_to(shell, Step::Site, cx);
}

pub(super) fn edit(
    shell: &mut Shell,
    account: &TicketAccount,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    place(shell, account.site, Some(account), window, cx);
}

fn place(
    shell: &mut Shell,
    site: TicketSite,
    account: Option<&TicketAccount>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let mut field = |hint: &str, value: String| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(hint))
                .default_value(value)
        });
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => submit(shell, window, cx),
                InputEvent::Change => {
                    if let Some(guide) = shell.accounts_page.tickets.guide.as_mut() {
                        guide.failed = None;
                    }
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
        input
    };
    let address = account.map(|a| a.name().to_owned()).unwrap_or_default();
    let login = account.and_then(|a| a.login.clone()).unwrap_or_default();
    let address = field(guide(site).address_hint, address);
    let login = field("ui.tickets.guide.login_hint", login);
    address.update(cx, |input, cx| input.focus(window, cx));
    let step = Step::Place(Place {
        id: account.map(|a| a.id.clone()),
        site,
        address,
        login,
    });
    go_to(shell, step, cx);
}

/// Saves the account, then tests it.
fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(guide) = shell.accounts_page.tickets.guide.as_mut() else {
        return;
    };
    let Step::Place(place) = &guide.step else {
        return;
    };
    if guide.busy {
        return;
    }
    let address = place.address.read(cx).value().trim().to_owned();
    let login = place.login.read(cx).value().trim().to_owned();
    guide.failed = address_problem(place.site, &address);
    cx.notify();
    if guide.failed.is_some() {
        return;
    }
    let id = place.id.clone();
    let draft = TicketAccountDraft {
        address,
        login: (!login.is_empty()).then_some(login),
    };
    guide.busy = true;
    run(
        shell,
        window,
        cx,
        move |client| client.save_ticket_account(id.as_deref(), &draft),
        |shell, result, window, cx| match result {
            Ok(account) => {
                let id = account.id.clone();
                go_to(shell, Step::Test(account), cx);
                load(shell, window, cx);
                test(shell, id, window, cx);
            }
            Err(e) => {
                if let Some(guide) = shell.accounts_page.tickets.guide.as_mut() {
                    guide.busy = false;
                    guide.failed = Some(e.to_string());
                }
            }
        },
    );
}

/// Esc. A guide that saves stays.
pub(super) fn close(shell: &mut Shell) -> bool {
    let guide = &mut shell.accounts_page.tickets.guide;
    match guide {
        Some(open) => {
            if !open.busy {
                *guide = None;
            }
            true
        }
        None => false,
    }
}

// ---------------------------------------------------------------- drawing

pub(super) fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let open = shell.accounts_page.tickets.guide.as_ref()?;
    let of_site = |key, site| trf(key, &[("site", guide(site).name.to_owned())]);
    let title = match &open.step {
        Step::Site => tr("ui.tickets.guide.title"),
        Step::Place(place) if place.id.is_some() => {
            of_site("ui.tickets.guide.title_edit", place.site)
        }
        Step::Place(place) => of_site("ui.tickets.guide.title_site", place.site),
        Step::Test(account) => ticket_account_label(account),
    };
    let x = dialog_close("ticket-guide-x", !open.busy);
    let x = if open.busy { x } else { closes(x, cx) };
    let panel = modal_panel(560.).child(dialog_title(title, x));
    let body = div().flex().flex_col().gap_4();
    let body = match &open.step {
        Step::Site => sites(body, cx),
        Step::Place(place) => fields(body, open, place, cx),
        Step::Test(account) => tested(body, shell, open, account, cx),
    };
    let step = std::mem::discriminant(&open.step);
    let panel = panel.child(zones::turning(
        "ticket-guide-step",
        step,
        theme::SURFACE,
        body,
    ));
    Some(modal("ticket-guide", panel))
}

fn closes(button: Stateful<Div>, cx: &mut Context<Shell>) -> Stateful<Div> {
    button.on_click(cx.listener(|shell, _, _, cx| {
        close(shell);
        cx.notify();
    }))
}

fn sites(panel: Div, cx: &mut Context<Shell>) -> Div {
    let choices = SITES.map(|site| {
        let words = guide(site);
        focusable(
            div()
                .id(SharedString::from(format!("ticket-site-{site:?}")))
                .flex()
                .items_center()
                .gap_3()
                .p_4()
                .rounded(theme::radius())
                .border_1()
                .border_color(c(theme::BORDER_STRONG))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(words.name)
                .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
        )
        .child(site_logo(site, 28.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(words.name))
                .child(muted(tr(words.about))),
        )
        .child(icon_colored(
            AppIcon::ChevronRight,
            ICON,
            theme::TEXT_SUBTLE,
        ))
        .on_click(cx.listener(move |shell, _, window, cx| place(shell, site, None, window, cx)))
    });
    panel
        .child(muted(tr("ui.tickets.guide.ask")))
        .child(div().flex().flex_col().gap_3().children(choices))
}

fn heading(key: &str) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(tr(key))
}

/// What to type in a terminal so that HoneyPot can read the site, and where its program is.
fn connection(open: &Guide, site: TicketSite, cx: &mut Context<Shell>) -> Div {
    let words = guide(site);
    let lines = words.commands.iter().map(|command| {
        let command = *command;
        let sign = match open.copied == Some(command) {
            true => AppIcon::Check,
            false => AppIcon::Copy,
        };
        let copy = icon_button(
            SharedString::from(format!("ticket-copy-{command}")),
            sign,
            tr("ui.tickets.guide.copy"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
            if let Some(guide) = shell.accounts_page.tickets.guide.as_mut() {
                guide.copied = Some(command);
            }
            cx.notify();
        }));
        let line = div()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(command))
            .child(copy);
        mono_block(line).py_1()
    });
    let lines: Vec<_> = lines.collect();
    let install = button_with_icon(
        "ticket-install",
        AppIcon::External,
        trf(
            "ui.tickets.guide.install",
            &[("program", words.program.to_owned())],
        ),
        BtnKind::Secondary,
    )
    .on_click(move |_, _, _| {
        let _ = crate::opener::open_url(words.install);
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .children(lines)
        .child(div().flex().child(install))
}

fn fields(panel: Div, open: &Guide, place: &Place, cx: &mut Context<Shell>) -> Div {
    let words = guide(place.site);
    let field = |label: &str, help: &str, input: &Entity<InputState>| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
            .child(Input::new(input).aria_label(tr(label)))
            .child(muted(tr(help)))
    };
    let connect = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(heading("ui.tickets.guide.connect"))
        .child(muted(tr(words.connect)))
        .child(connection(open, place.site, cx));
    let login = words.login.then(|| {
        field(
            "ui.tickets.guide.login",
            "ui.tickets.guide.login_help",
            &place.login,
        )
    });
    let read = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(heading("ui.tickets.guide.place"))
        .child(field(words.address, words.address_help, &place.address))
        .children(login);
    let go = match place.id {
        Some(_) => "ui.tickets.guide.save",
        None => "ui.tickets.guide.add",
    };
    let go = button("ticket-guide-go", tr(go), BtnKind::Primary);
    let go = if open.busy {
        disabled_primary(go)
    } else {
        go.on_click(cx.listener(|shell, _, window, cx| submit(shell, window, cx)))
    };
    // A saved account stays on its site.
    let back = (place.id.is_none() && !open.busy).then(|| {
        button_with_icon(
            "ticket-guide-back",
            AppIcon::Back,
            tr("ui.tickets.guide.back"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|shell, _, _, cx| add(shell, cx)))
    });
    panel
        .child(connect)
        .child(read)
        .children(open.failed.clone().map(|why| alert("ticket-failed", why)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .children(back)
                .child(div().flex_1())
                .child(go),
        )
}

fn tested(
    panel: Div,
    shell: &Shell,
    open: &Guide,
    account: &TicketAccount,
    cx: &mut Context<Shell>,
) -> Div {
    let foot = || div().flex().justify_end().gap_2();
    let done = |label, kind, cx: &mut Context<Shell>| {
        closes(button("ticket-guide-done", tr(label), kind), cx)
    };
    let sign = |name, color, text: &str| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(name, 20., color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr(text)),
            )
    };
    match shell.accounts_page.tickets.tested(&account.id) {
        Some(Some(Ok(()))) => panel
            .child(sign(
                AppIcon::CircleCheck,
                theme::SUCCESS,
                "ui.tickets.guide.works",
            ))
            .child(muted(tr("ui.tickets.guide.next")))
            .child(foot().child(done("ui.tickets.guide.done", BtnKind::Primary, cx))),
        Some(Some(Err(why))) => {
            let changed = account.clone();
            let change = button(
                "ticket-guide-change",
                tr("ui.tickets.guide.change"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |shell, _, window, cx| edit(shell, &changed, window, cx)));
            let id = account.id.clone();
            let again = button(
                "ticket-guide-again",
                tr("ui.tickets.guide.again"),
                BtnKind::Primary,
            )
            .on_click(cx.listener(move |shell, _, window, cx| {
                test(shell, id.clone(), window, cx);
            }));
            panel
                .child(sign(
                    AppIcon::Failure,
                    theme::DANGER,
                    "ui.tickets.guide.fails",
                ))
                .child(alert("ticket-test-failed", why.clone()))
                .child(muted(tr("ui.tickets.guide.fails_help")))
                .child(connection(open, account.site, cx))
                .child(
                    foot()
                        .child(done("ui.tickets.guide.close", BtnKind::Secondary, cx))
                        .child(change)
                        .child(again),
                )
        }
        _ => panel
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(spinner("ticket-guide-testing"))
                    .child(tr("ui.tickets.guide.testing")),
            )
            .child(foot().child(done("ui.tickets.guide.close", BtnKind::Secondary, cx))),
    }
}
