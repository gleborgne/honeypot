//! Under which account a run or a chat works (spec §14, "Several accounts"): the menu to change it
//! by hand, and what is said when it has nothing left. The rules are in
//! [`honeypot_view::accounts`].

use gpui_kit::*;
use honeypot_client::board::RunAgents;
use honeypot_client::{ChatDetail, ServiceClient};
use honeypot_core::{AgentRef, ChatId, ExecutionId};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::accounts::{Tab, show};
use super::cut_notice;
use super::pickers::{Menu, below, menu_box, menu_title};
use super::thread::agent_controls::{above, choice, menu_button};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts::{self, Choice, OutOfCredit};

/// What goes on under an account.
#[derive(Debug, Clone)]
pub enum Work {
    Run(ExecutionId),
    Chat(ChatId),
}

fn switch(shell: &mut Shell, work: Work, to: String, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu = None;
    let at = match &work {
        Work::Run(_) => shell.open_machine(),
        Work::Chat(_) => None,
    };
    let job = move |client: &dyn ServiceClient| match &work {
        Work::Run(execution) => client.switch_run_account(execution, &to),
        Work::Chat(chat) => client.switch_chat_account(chat, &to),
    };
    shell.call_to(at, window, cx, job, |_, _, _, _| {});
    cx.notify();
}

/// The account that works, and the menu of the others. Nothing where there is no choice.
pub fn picker(
    shell: &Shell,
    menu: Menu,
    quota: &str,
    work: Work,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let now = Timestamp::now();
    let side = match &work {
        Work::Run(_) => shell.open_side(),
        Work::Chat(_) => &shell.store,
    };
    let choices = accounts::choices(&side.accounts, quota, now, &TimeZone::system());
    let current = choices.iter().find(|choice| choice.current)?;
    let label = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .child(icon(AppIcon::Accounts, ICON))
        .child(
            div()
                .min_w_0()
                .max_w(px(160.))
                .truncate()
                .child(current.name.clone()),
        )
        .into_any_element();
    let tip = trf("ui.accounts.choose.tip", &[("name", current.name.clone())]);
    let button = menu_button("account-menu", menu, tip, label, cx);
    let list = (shell.open_menu == Some(menu)).then(|| {
        let rows = choices
            .into_iter()
            .map(|choice| line(choice, work.clone(), cx));
        let rows: Vec<_> = rows.collect();
        let view = menu_box("account-choices")
            .w(px(320.))
            .child(menu_title(tr("ui.accounts.choose")))
            .children(rows)
            .child(menu_title(tr("ui.accounts.choose.help")))
            .children(set_here(shell, &work).then(|| settings(cx)));
        match menu {
            // A chat has it at the top of the page.
            Menu::ChatAccount => below(view, true),
            _ => above(view, false),
        }
    });
    Some(div().relative().min_w_0().child(button).children(list))
}

fn line(account: Choice, work: Work, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = format!("account-{}", account.quota);
    let color = if account.signed_out {
        theme::TEXT_SUBTLE
    } else {
        theme::TEXT
    };
    let hint = Some(account.level);
    let row = choice(id, account.name, hint, account.current, color);
    if account.signed_out {
        return disabled(row);
    }
    let (quota, current) = (account.quota, account.current);
    row.on_click(cx.listener(move |shell, _, window, cx| {
        if current {
            shell.open_menu = None;
            cx.notify();
        } else {
            switch(shell, work.clone(), quota.clone(), window, cx);
        }
    }))
}

/// The page of the accounts is about this computer: it is no help for a run on another one.
fn set_here(shell: &Shell, work: &Work) -> bool {
    matches!(work, Work::Chat(_)) || shell.open_machine().is_none()
}

fn settings(cx: &mut Context<Shell>) -> Stateful<Div> {
    let name = tr("ui.accounts.choose.setup").to_string();
    choice("account-setup".into(), name, None, false, theme::TEXT)
        .on_click(cx.listener(|shell, _, window, cx| open_settings(shell, window, cx)))
}

fn open_settings(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu = None;
    show(shell, Tab::Agents, window, cx);
}

// ---------------------------------------------------------------- nothing left

/// The accounts of the runs of a task that have nothing left.
pub fn of_task(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    of_runs(shell, shell.thread.runs.iter().collect(), false, cx)
}

/// The same under what the task asks: one line each, the request keeps the room.
pub fn beside_requests(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    of_runs(shell, shell.thread.runs.iter().collect(), true, cx)
}

/// The same for one run.
pub fn of_run(shell: &Shell, run: &ExecutionId, cx: &mut Context<Shell>) -> Option<Div> {
    let mut runs: Vec<_> = shell.thread.runs.iter().collect();
    runs.retain(|r| &r.execution == run);
    of_runs(shell, runs, false, cx)
}

fn of_runs(
    shell: &Shell,
    runs: Vec<&RunAgents>,
    short: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    // What its accounts have left is not known, and nothing can be asked of it.
    if cut_notice::open_is_quiet(shell) {
        return None;
    }
    let (now, tz) = (Timestamp::now(), TimeZone::system());
    let mut cards = Vec::new();
    for run in runs {
        for out in accounts::run_out_of_credit(&shell.open_side().accounts, run, now, &tz) {
            let work = Work::Run(run.execution.clone());
            cards.push(if short || !is_stopped(shell, run) {
                line_of(shell, out, &work, cx)
            } else {
                card(shell, out, &work, cx)
            });
        }
    }
    (!cards.is_empty()).then(|| div().flex().flex_col().gap_3().children(cards))
}

/// The page of the task shows what is left of its accounts now: the menu of the accounts is open, a
/// run waits for credit, or one had nothing left the last time they were read.
pub fn needs_levels(shell: &Shell) -> bool {
    let (now, tz) = (Timestamp::now(), TimeZone::system());
    let view = &shell.open_side().accounts;
    matches!(shell.open_menu, Some(Menu::Account(_)))
        || (shell.thread.runs.iter()).any(|run| {
            is_stopped(shell, run) || !accounts::run_out_of_credit(view, run, now, &tz).is_empty()
        })
}

/// Does this run wait for credit, as far as the Board knows?
fn is_stopped(shell: &Shell, run: &RunAgents) -> bool {
    let mut tasks = shell.store.board.iter();
    let task = tasks.find(|task| Some(&task.id) == shell.thread.task.as_ref());
    task.is_some_and(|task| accounts::stopped_by_credit(task, &run.execution))
}

/// The same for one agent, over its message box.
pub fn of_agent(shell: &Shell, agent: &AgentRef, cx: &mut Context<Shell>) -> Option<Div> {
    if cut_notice::open_is_quiet(shell) {
        return None;
    }
    let mut runs = shell.thread.runs.iter();
    let run = runs.find(|run| run.execution == agent.execution)?;
    let found = run.agents.iter().find(|a| a.id == agent.agent)?;
    let (now, tz) = (Timestamp::now(), TimeZone::system());
    let view = &shell.open_side().accounts;
    let out = accounts::agent_out_of_credit(view, run, found, now, &tz)?;
    let work = Work::Run(run.execution.clone());
    let said = if is_stopped(shell, run) {
        card(shell, out, &work, cx)
    } else {
        line_of(shell, out, &work, cx)
    };
    Some(said.mb_2())
}

pub fn of_chat(shell: &Shell, detail: &ChatDetail, cx: &mut Context<Shell>) -> Option<Div> {
    let out = accounts::chat_out_of_credit(
        &shell.store.accounts,
        detail.conversation.quota.as_deref(),
        detail.live.as_ref(),
        Timestamp::now(),
        &TimeZone::system(),
    )?;
    Some(card(shell, out, &Work::Chat(detail.summary.id.clone()), cx).mb_2())
}

/// "Go on with Pro".
fn go_on(
    quota: &str,
    account: Choice,
    work: &Work,
    kind: BtnKind,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = SharedString::from(format!("go-on-{quota}-{}", account.quota));
    let label = trf("ui.accounts.out.go_on", &[("name", account.name)]);
    let (work, to) = (work.clone(), account.quota);
    button_plain(id, label, kind, account.level).on_click(
        cx.listener(move |shell, _, window, cx| {
            switch(shell, work.clone(), to.clone(), window, cx)
        }),
    )
}

fn retry(quota: String, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = SharedString::from(format!("retry-{quota}"));
    let tip = tr("ui.accounts.out.retry_tip").to_string();
    let retry = button_plain(id, tr("ui.accounts.out.retry"), BtnKind::Secondary, tip);
    retry.on_click(cx.listener(move |shell, _, window, cx| {
        let quota = quota.clone();
        shell.call_to(
            shell.open_machine(),
            window,
            cx,
            move |client| client.retry_quota(&quota),
            |_, _, _, _| {},
        );
    }))
}

/// The same on one quiet line: something else asks for the human, or the work still goes on.
fn line_of(shell: &Shell, out: OutOfCredit, work: &Work, cx: &mut Context<Shell>) -> Div {
    let Work::Run(run) = work else {
        return card(shell, out, work, cx);
    };
    let mut runs = shell.thread.runs.iter();
    let stopped = (runs.find(|r| &r.execution == run)).is_some_and(|run| is_stopped(shell, run));
    let help = if stopped {
        out.help.into()
    } else {
        tr("ui.accounts.out.soon")
    };
    let ready = out.others.into_iter().find(|other| other.ready);
    let button = match ready {
        Some(account) => Some(go_on(&out.quota, account, work, BtnKind::Secondary, cx)),
        None => stopped.then(|| retry(out.quota.clone(), cx)),
    };
    let words = div()
        .id(SharedString::from(format!("no-credit-{}", out.quota)))
        .flex_1()
        .min_w_0()
        .truncate()
        .child(out.title);
    div()
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .pl_3()
        .pr(px(6.))
        .py(px(5.))
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .text_size(theme::text_secondary())
        .child(icon_colored(AppIcon::Accounts, ICON, theme::TEXT_SUBTLE))
        .child(with_tooltip(words, help))
        .children(button.map(|button| low(button).flex_none()))
}

/// "Claude has no credit left", the accounts that can take over, and "try again".
fn card(shell: &Shell, out: OutOfCredit, work: &Work, cx: &mut Context<Shell>) -> Div {
    let chat = matches!(work, Work::Chat(_));
    let (ready, rest): (Vec<_>, Vec<_>) = out.others.into_iter().partition(|o| o.ready);
    let mut kind = BtnKind::Primary;
    let mut buttons = div().flex().flex_wrap().items_center().gap_2();
    for account in ready {
        buttons = buttons.child(go_on(&out.quota, account, work, kind, cx));
        kind = BtnKind::Secondary;
    }
    if !chat {
        buttons = buttons.child(retry(out.quota.clone(), cx));
    }
    let id = SharedString::from(format!("accounts-of-{}", out.quota));
    buttons = buttons.children(set_here(shell, work).then(|| {
        button(id, tr("ui.accounts.choose.setup"), BtnKind::Ghost)
            .on_click(cx.listener(|shell, _, window, cx| open_settings(shell, window, cx)))
    }));
    let more = chat.then(|| tr("ui.accounts.out.chat"));
    let help = match more {
        Some(more) => format!("{} {more}", out.help),
        None => out.help,
    };
    div()
        .flex()
        .items_start()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .bg(theme::accent_soft())
        .border_1()
        .border_color(c(theme::ACCENT))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                .child(icon(AppIcon::Accounts, ICON)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                        .child(out.title),
                )
                .child(
                    div()
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(help),
                )
                .children(
                    rest.into_iter()
                        .map(|other| muted(format!("{} · {}", other.name, other.level))),
                )
                .child(buttons.pt_1()),
        )
}

fn button_plain(
    id: SharedString,
    label: SharedString,
    kind: BtnKind,
    tip: String,
) -> Stateful<Div> {
    with_tooltip(button(id, label, kind), tip.into())
}
