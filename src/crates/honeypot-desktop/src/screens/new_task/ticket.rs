//! "Import a ticket": the dialog of a new task shows the tickets of an account, or takes the link
//! of one, then goes back to the text, filled with it. The task keeps the link.

use super::*;
use crate::screens::accounts::{Tab, show};
use crate::screens::project_form::set_text;
use gpui_kit::component::input::{Input, InputState};
use honeypot_core::{Ticket, TicketAccount, TicketLine};
use honeypot_view::tickets;

/// Tallest the list gets.
const LIST: f32 = 380.;

#[derive(Default)]
pub(super) struct TicketState {
    /// The dialog shows the tickets instead of the text.
    pick: Option<Pick>,
    chosen: Option<Chosen>,
    /// Counts the questions: an answer to an older one is dropped.
    asked: usize,
}

struct Pick {
    words: Entity<InputState>,
    /// `None`: not read yet.
    accounts: Option<Vec<TicketAccount>>,
    /// The id of the one shown.
    account: Option<String>,
    found: Vec<TicketLine>,
    /// A list was read: an empty one means that nothing matches.
    read: bool,
    busy: bool,
    failed: Option<SharedString>,
}

struct Chosen {
    url: String,
    reference: String,
    /// What it put in the box.
    text: String,
}

impl TicketState {
    /// The link the task will keep.
    pub(super) fn url(&self) -> Option<String> {
        Some(self.chosen.as_ref()?.url.clone())
    }

    /// Back to the text. `false`: it was there.
    pub(super) fn stop_picking(&mut self) -> bool {
        self.asked += 1;
        self.pick.take().is_some()
    }

    pub(super) fn forget(&mut self) {
        self.stop_picking();
        self.chosen = None;
    }
}

/// Esc in the list of the tickets goes back to the text. `false`: the list was not there.
pub fn back(shell: &mut Shell) -> bool {
    shell.new_task.is_open() && shell.new_task.ticket.stop_picking()
}

pub(super) fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let words = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.tickets.pick.search")));
    cx.subscribe_in(
        &words,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                search(shell, window, cx);
            }
        },
    )
    .detach();
    words.update(cx, |input, cx| input.focus(window, cx));
    shell.new_task.ticket.pick = Some(Pick {
        words,
        accounts: None,
        account: None,
        found: Vec::new(),
        read: false,
        busy: false,
        failed: None,
    });
    ask(
        shell,
        window,
        cx,
        |client| client.ticket_accounts(),
        |shell, accounts, window, cx| {
            let side = shell.new_task.side(&shell.store);
            let scope = shell.new_task.links.scope(&side.tree);
            let Some(pick) = shell.new_task.ticket.pick.as_mut() else {
                return;
            };
            match accounts {
                Some(accounts) => {
                    // The tickets of the project of the task come first.
                    let near = |a: &&TicketAccount| a.projects.iter().any(|p| scope.contains(p));
                    let first = accounts.iter().find(near).or(accounts.first());
                    pick.account = first.map(|account| account.id.clone());
                    pick.accounts = Some(accounts);
                    if pick.account.is_some() {
                        search(shell, window, cx);
                    }
                }
                None => pick.failed = Some(tr("ui.tickets.accounts.unknown")),
            }
        },
    );
}

/// Asks the machine of the task. Only the answer to the last question counts.
fn ask<T: Send + 'static>(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = Arc::clone(&shell.new_task.side(&shell.store).client);
    let state = &mut shell.new_task.ticket;
    state.asked += 1;
    let asked = state.asked;
    if let Some(pick) = state.pick.as_mut() {
        pick.busy = true;
        pick.failed = None;
    }
    description::spawn_on(client, window, cx, job, move |shell, answer, window, cx| {
        let state = &mut shell.new_task.ticket;
        if state.asked != asked {
            return;
        }
        if let Some(pick) = state.pick.as_mut() {
            pick.busy = false;
        }
        match answer {
            Ok(answer) => done(shell, answer, window, cx),
            Err(error) => {
                if let Some(pick) = state.pick.as_mut() {
                    pick.failed = Some(error.to_string().into());
                }
            }
        }
        cx.notify();
    });
    cx.notify();
}

fn search(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(pick) = shell.new_task.ticket.pick.as_ref() else {
        return;
    };
    let words = pick.words.read(cx).value().trim().to_owned();
    if tickets::is_link(&words) {
        import(shell, words, window, cx);
        return;
    }
    let Some(account) = pick.account.clone() else {
        return;
    };
    ask(
        shell,
        window,
        cx,
        move |client| client.tickets(&account, &words),
        |shell, found, _, _| {
            if let Some(pick) = shell.new_task.ticket.pick.as_mut() {
                pick.found = found;
                pick.read = true;
            }
        },
    );
}

fn import(shell: &mut Shell, url: String, window: &mut Window, cx: &mut Context<Shell>) {
    ask(shell, window, cx, move |client| client.ticket(&url), fill);
}

fn fill(shell: &mut Shell, ticket: Ticket, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.new_task;
    let before = st.ticket.chosen.take();
    let before = before.as_ref().map(|chosen| chosen.text.as_str());
    let text = tickets::with_ticket(&st.text.value(cx), before, &ticket);
    st.text.set_value(text, window, cx);
    st.ticket.chosen = Some(Chosen {
        text: tickets::text_of(&ticket),
        url: ticket.url,
        reference: ticket.reference,
    });
    st.ticket.stop_picking();
    st.notice = None;
    st.text.focus(window, cx);
}

/// Demo: the list of the tickets.
pub fn demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    open(shell, window, cx);
}

/// Over the text: the button that imports, or the ticket the task is linked to.
pub(super) fn row(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.new_task;
    let row = div().flex().flex_none().items_center().gap_2();
    let Some(chosen) = &st.ticket.chosen else {
        let button = button_with_icon(
            "new-ticket",
            AppIcon::Export,
            tr("ui.tickets.import"),
            BtnKind::Secondary,
        );
        return row.child(if st.busy {
            disabled(button)
        } else {
            button.on_click(cx.listener(|this, _, window, cx| open(this, window, cx)))
        });
    };
    let url = chosen.url.clone();
    let link = focusable(
        div()
            .id("new-ticket-link")
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .role(Role::Link)
            .aria_label(url.clone())
            .text_color(c(theme::LINK))
            .child(url.clone()),
    )
    .on_click(move |_, _, _| {
        let _ = crate::opener::open_url(&url);
    });
    let remove = icon_button(
        "new-ticket-remove",
        AppIcon::Close,
        tr("ui.tickets.unlink"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        let st = &mut this.new_task;
        // The text goes with it, unless the human changed it.
        if let Some(chosen) = st.ticket.chosen.take()
            && st.text.value(cx).trim() == chosen.text.trim()
        {
            st.text.set_value("", window, cx);
        }
        cx.notify();
    }));
    row.text_size(theme::text_secondary())
        .child(muted(tr("ui.tickets.linked")).flex_none())
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .child(chosen.reference.clone()),
        )
        .child(link)
        .children((!st.busy).then_some(remove))
}

/// The dialog, while a ticket is chosen.
pub(super) fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let pick = shell.new_task.ticket.pick.as_ref()?;
    let close = dialog_close("new-task-x", true).on_click(cx.listener(|this, _, _, cx| {
        close(this);
        cx.notify();
    }));
    let accounts = pick.accounts.as_deref().unwrap_or_default();
    let go = button_with_icon(
        "ticket-go",
        AppIcon::Search,
        tr("ui.tickets.pick.go"),
        BtnKind::Secondary,
    );
    let go = if pick.busy {
        disabled(go)
    } else {
        go.on_click(cx.listener(|this, _, window, cx| search(this, window, cx)))
    };
    let field = Input::new(&pick.words).aria_label(tr("ui.tickets.pick.search"));
    let bar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(field))
        .child(go);
    // One account needs no choice, but its name says where the tickets come from.
    let names = accounts.iter().map(|account| {
        let id = account.id.clone();
        let selected = pick.account.as_ref() == Some(&id);
        choice(
            SharedString::from(format!("ticket-account-{id}")),
            label(account),
            selected,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if let Some(pick) = this.new_task.ticket.pick.as_mut() {
                pick.account = Some(id.clone());
                pick.found.clear();
                pick.read = false;
                // A link names its own place: it does not search another account.
                if tickets::is_link(&pick.words.read(cx).value()) {
                    let words = pick.words.clone();
                    set_text(&words, "", window, cx);
                }
            }
            search(this, window, cx);
        }))
    });
    let names = div().flex().flex_none().flex_wrap().gap_2().children(names);
    let back = button_with_icon(
        "ticket-back",
        AppIcon::Back,
        tr("ui.tickets.pick.back"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, window, cx| {
        back(this);
        this.new_task.text.focus(window, cx);
        cx.notify();
    }));
    // The settings are those of this computer: another machine has its own, on its own screen.
    let manage = shell.new_task.machine.is_none().then(|| {
        button_with_icon(
            "ticket-accounts",
            AppIcon::Settings,
            tr("ui.tickets.pick.accounts"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| show(this, Tab::Tickets, window, cx)))
    });
    let foot = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .justify_between()
        .gap_2()
        .child(back)
        .children(manage);
    let panel = modal_panel(WIDTH)
        .max_h(relative(0.94))
        .child(dialog_title(tr("ui.tickets.pick.title"), close).flex_none())
        .child(bar)
        .children((!accounts.is_empty()).then_some(names))
        .child(list(shell, pick, cx))
        .child(foot);
    Some(modal(LAYER, panel))
}

/// `github.com/acme/shop`, and the user when it names one.
pub(crate) fn label(account: &TicketAccount) -> SharedString {
    match &account.login {
        Some(login) => format!("{} · {login}", account.name()).into(),
        None => account.name().to_owned().into(),
    }
}

fn list(shell: &Shell, pick: &Pick, cx: &mut Context<Shell>) -> Stateful<Div> {
    let body = div()
        .id("ticket-list")
        .flex()
        .flex_col()
        .flex_shrink_1()
        .min_h(px(120.))
        .max_h(px(LIST))
        .overflow_y_scroll();
    if let Some(why) = &pick.failed {
        return body.child(
            div()
                .id("ticket-failed")
                .role(Role::Alert)
                .text_color(c(theme::DANGER))
                .child(why.clone()),
        );
    }
    if pick.busy {
        return body.child(muted(tr("ui.tickets.pick.loading")));
    }
    if pick.accounts.as_ref().is_some_and(Vec::is_empty) {
        return body.child(muted(tr("ui.tickets.pick.no_account")));
    }
    if pick.read && pick.found.is_empty() {
        return body.child(muted(tr("ui.tickets.pick.none")));
    }
    body.children(pick.found.iter().map(|ticket| line(shell, ticket, cx)))
}

fn line(shell: &Shell, ticket: &TicketLine, cx: &mut Context<Shell>) -> Stateful<Div> {
    let url = ticket.url.clone();
    let mut about = vec![ticket.place.clone(), ticket.state.clone()];
    if tickets::has_task(&shell.store.board, &url) {
        about.push(tr("ui.tickets.pick.taken").to_string());
    }
    about.retain(|word| !word.is_empty());
    focusable(
        div()
            .id(SharedString::from(format!("ticket-{url}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .min_h(px(38.))
            .px_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{} {}", ticket.reference, ticket.title))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(
        div()
            .flex_none()
            .min_w(px(56.))
            .font_family(theme::mono())
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(ticket.reference.clone()),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(ticket.title.clone()),
    )
    .child(muted(about.join(" · ")).flex_none())
    .on_click(cx.listener(move |this, _, window, cx| import(this, url.clone(), window, cx)))
}
