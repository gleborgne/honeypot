//! The dialogs of the Accounts page: add, rename, sign out, remove. What goes wrong is said in the
//! dialog, which stays open.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::HarnessKind;

use crate::app::Shell;
use crate::screens::sign_in;
use honeypot_client::{AccountRemoval, ClientResult, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts::{self, AccountRow};
use honeypot_view::gauge;

pub struct Dialog {
    about: About,
    busy: bool,
    error: Option<String>,
}

enum About {
    Add {
        harness: HarnessKind,
        name: Entity<InputState>,
    },
    Rename {
        quota: String,
        name: Entity<InputState>,
    },
    SignOut(AccountRow),
    Remove {
        account: AccountRow,
        /// The work that goes on under it: it cannot go yet.
        used_by: Vec<String>,
    },
}

/// What the service answered.
enum Done {
    Yes,
    /// The quota of the new account.
    Added(String),
    InUse(Vec<String>),
}

fn open(shell: &mut Shell, about: About, cx: &mut Context<Shell>) {
    shell.accounts = Some(Dialog {
        about,
        busy: false,
        error: None,
    });
    cx.notify();
}

fn name_field(value: String, window: &mut Window, cx: &mut Context<Shell>) -> Entity<InputState> {
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(tr("ui.accounts.add.name_hint"))
            .default_value(value)
    });
    cx.subscribe_in(
        &name,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => confirm(shell, window, cx),
            InputEvent::Change => {
                if let Some(dialog) = shell.accounts.as_mut() {
                    dialog.error = None;
                }
                cx.notify();
            }
            _ => {}
        },
    )
    .detach();
    name.update(cx, |input, cx| input.focus(window, cx));
    name
}

pub(super) fn add(
    shell: &mut Shell,
    harness: HarnessKind,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = name_field(String::new(), window, cx);
    open(shell, About::Add { harness, name }, cx);
}

pub(super) fn rename(
    shell: &mut Shell,
    account: AccountRow,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = name_field(account.name, window, cx);
    let quota = account.quota;
    open(shell, About::Rename { quota, name }, cx);
}

pub(super) fn sign_out(
    shell: &mut Shell,
    account: AccountRow,
    _: &mut Window,
    cx: &mut Context<Shell>,
) {
    open(shell, About::SignOut(account), cx);
}

pub(super) fn remove(
    shell: &mut Shell,
    account: AccountRow,
    _: &mut Window,
    cx: &mut Context<Shell>,
) {
    let used_by = Vec::new();
    open(shell, About::Remove { account, used_by }, cx);
}

/// Esc. A dialog that waits for an answer stays.
pub fn close_dialog(shell: &mut Shell) -> bool {
    match &shell.accounts {
        Some(dialog) => {
            if !dialog.busy {
                shell.accounts = None;
            }
            true
        }
        None => false,
    }
}

fn problem(shell: &Shell, harness: HarnessKind, name: &str, but: Option<&str>) -> Option<String> {
    let mut harnesses = shell.store.accounts.harnesses.iter();
    let harness = harnesses.find(|h| h.harness == harness)?;
    accounts::name_problem(harness, name, but)
}

type Job = Box<dyn FnOnce(&dyn ServiceClient) -> ClientResult<Done> + Send>;

/// The work of the dialog, or why it cannot be done.
fn job(shell: &Shell, about: &About, cx: &App) -> Result<Job, String> {
    let typed = |name: &Entity<InputState>| name.read(cx).value().trim().to_string();
    Ok(match about {
        About::Add { harness, name } => {
            let (harness, name) = (*harness, typed(name));
            if let Some(problem) = problem(shell, harness, &name, None) {
                return Err(problem);
            }
            Box::new(move |client| client.add_account(harness, &name).map(Done::Added))
        }
        About::Rename { quota, name } => {
            let (quota, name) = (quota.clone(), typed(name));
            let harness = shell.store.accounts.account(&quota).map(|(h, _)| h.harness);
            let problem = harness.and_then(|h| problem(shell, h, &name, Some(&quota)));
            if let Some(problem) = problem {
                return Err(problem);
            }
            Box::new(move |client| client.rename_account(&quota, &name).map(|_| Done::Yes))
        }
        About::SignOut(account) => {
            let quota = account.quota.clone();
            Box::new(move |client| client.sign_out_account(&quota).map(|_| Done::Yes))
        }
        About::Remove { account, .. } => {
            let quota = account.quota.clone();
            Box::new(move |client| {
                Ok(match client.remove_account(&quota)? {
                    AccountRemoval::Removed => Done::Yes,
                    AccountRemoval::InUse(work) => {
                        Done::InUse(work.iter().map(accounts::use_text).collect())
                    }
                })
            })
        }
    })
}

fn confirm(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(mut dialog) = shell.accounts.take() else {
        return;
    };
    if dialog.busy {
        shell.accounts = Some(dialog);
        return;
    }
    let job = job(shell, &dialog.about, cx);
    dialog.busy = job.is_ok();
    dialog.error = job.as_ref().err().cloned();
    shell.accounts = Some(dialog);
    cx.notify();
    let Ok(job) = job else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| Ok(job(client)),
        |shell, result, window, cx| {
            let Some(dialog) = shell.accounts.as_mut() else {
                return;
            };
            dialog.busy = false;
            match result {
                Ok(Done::Yes) => shell.accounts = None,
                Ok(Done::Added(quota)) => {
                    shell.accounts = None;
                    sign_in::start(shell, quota, window, cx);
                }
                Ok(Done::InUse(work)) => {
                    if let About::Remove { used_by, .. } = &mut dialog.about {
                        *used_by = work;
                    }
                }
                Err(e) => dialog.error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

// ---------------------------------------------------------------- drawing

pub fn render_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.accounts.as_ref()?;
    let (title, action, kind) = match &dialog.about {
        About::Add { harness, .. } => (
            trf(
                "ui.accounts.add.title",
                &[("harness", gauge::harness_name(*harness))],
            ),
            "ui.accounts.add.confirm",
            BtnKind::Primary,
        ),
        About::Rename { .. } => (
            tr("ui.accounts.rename.title"),
            "ui.accounts.rename.confirm",
            BtnKind::Primary,
        ),
        About::SignOut(account) => (
            trf(
                "ui.accounts.sign_out.title",
                &[("name", account.name.clone())],
            ),
            "ui.accounts.sign_out",
            BtnKind::Danger,
        ),
        About::Remove { account, .. } => (
            trf(
                "ui.accounts.remove.title",
                &[("name", account.name.clone())],
            ),
            "ui.accounts.remove.confirm",
            BtnKind::Danger,
        ),
    };
    let mut close = dialog_close("account-dialog-x", !dialog.busy);
    let mut cancel = button(
        "account-dialog-cancel",
        tr("ui.accounts.cancel"),
        BtnKind::Secondary,
    );
    let mut go = button("account-dialog-go", tr(action), kind);
    if dialog.busy {
        go = disabled(go);
        cancel = disabled(cancel);
    } else {
        close = close.on_click(cx.listener(|shell, _, _, cx| {
            close_dialog(shell);
            cx.notify();
        }));
        cancel = cancel.on_click(cx.listener(|shell, _, _, cx| {
            close_dialog(shell);
            cx.notify();
        }));
        go = go.on_click(cx.listener(|shell, _, window, cx| confirm(shell, window, cx)));
    }
    // What uses the account may stop meanwhile: the button stays, to ask again.
    let error = dialog.error.clone().map(|e| {
        div()
            .text_color(c(theme::DANGER))
            .child(crate::app::banner::sentence(&e))
    });
    let panel = modal_panel(480.)
        .child(dialog_title(title, close))
        .children(body(&dialog.about))
        .children(error)
        .child(div().flex().justify_end().gap_2().child(cancel).child(go));
    Some(modal("account-dialog", panel))
}

fn body(about: &About) -> Vec<AnyElement> {
    let text = |key: &'static str| div().child(tr(key)).into_any_element();
    let quiet = |key: &'static str| muted(tr(key)).into_any_element();
    let field = |name: &Entity<InputState>| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr("ui.accounts.add.name")),
            )
            .child(Input::new(name))
            .into_any_element()
    };
    match about {
        About::Add { name, .. } => vec![
            field(name),
            quiet("ui.accounts.add.help"),
            quiet("ui.accounts.add.settings"),
        ],
        About::Rename { name, .. } => vec![field(name)],
        About::SignOut(account) => {
            let mut lines = vec![text("ui.accounts.sign_out.text")];
            if account.machine {
                lines.push(text("ui.accounts.sign_out.machine"));
            }
            lines
        }
        About::Remove { used_by, .. } if used_by.is_empty() => {
            vec![text("ui.accounts.remove.text")]
        }
        About::Remove { used_by, .. } => {
            let work = used_by.iter().map(|one| {
                div()
                    .flex()
                    .gap_2()
                    .child(div().pt(px(2.)).child(icon(AppIcon::Failure, ICON_SMALL)))
                    .child(div().flex_1().min_w_0().child(one.clone()))
            });
            let list = div()
                .id("account-used-by")
                .flex()
                .flex_col()
                .gap_1()
                .max_h(px(220.))
                .overflow_y_scroll()
                .children(work);
            vec![
                div()
                    .text_color(c(theme::DANGER))
                    .child(tr("ui.accounts.remove.used"))
                    .into_any_element(),
                list.into_any_element(),
            ]
        }
    }
}
