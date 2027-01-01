//! "Add a machine": the address of the tunnel, the key and a name. HoneyPot looks who answers
//! there first; only a machine that was seen can be added.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_client::link;
use honeypot_client::machine::{MachineInfo, Trouble};
use honeypot_core::MachineId;

use super::dialogs::{Dialog, cancel_button, close_button};
use crate::app::Shell;
use crate::machines;
use crate::screens::project_form::{set_text, text_input};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones;
use honeypot_view::machines::{Profile, already_known, os_name, tunnel_address};

pub struct Form {
    address: Entity<InputState>,
    name: Entity<InputState>,
    key: Entity<InputState>,
    look: Look,
    /// What is missing in the fields, or why the machine could not be added.
    error: Option<SharedString>,
}

/// What is known of the machine at this address, with this key.
enum Look {
    NotYet,
    /// The text of the fields that is being checked: an answer for an older one is dropped.
    Looking(u64),
    Found(Found),
    Refused(Trouble),
}

struct Found {
    machine: MachineInfo,
    /// The address, as the client takes it.
    url: String,
    key: String,
    /// It is this computer, or it is already there.
    in_the_way: Option<String>,
}

pub(super) fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let address = text_input("127.0.0.1:7421".into(), window, cx);
    let name = text_input(tr("ui.machines.add.name_hint"), window, cx);
    let key = text_input(tr("ui.machines.add.key_hint"), window, cx);
    key.update(cx, |key, cx| key.set_masked(true, window, cx));
    for (field, checked) in [(&address, true), (&key, true), (&name, false)] {
        cx.subscribe_in(
            field,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => go(shell, window, cx),
                // What was found was found with the text of before.
                InputEvent::Change => {
                    if let Some(form) = open_form(shell) {
                        form.error = None;
                        if checked {
                            form.look = Look::NotYet;
                        }
                    }
                    cx.notify();
                }
                _ => {}
            },
        )
        .detach();
    }
    address.update(cx, |input, cx| input.focus(window, cx));
    shell.machines.dialog = Some(Dialog::Add(Form {
        address,
        name,
        key,
        look: Look::NotYet,
        error: None,
    }));
    cx.notify();
}

fn open_form(shell: &mut Shell) -> Option<&mut Form> {
    match &mut shell.machines.dialog {
        Some(Dialog::Add(form)) => Some(form),
        _ => None,
    }
}

/// The main button: checks, then adds.
fn go(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match open_form(shell).map(|form| &form.look) {
        Some(Look::NotYet | Look::Refused(_)) => check(shell, window, cx),
        Some(Look::Found(found)) if found.in_the_way.is_none() => add(shell, window, cx),
        _ => {}
    }
}

fn check(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let service = shell.service.clone();
    let Some(form) = open_form(shell) else {
        return;
    };
    let key = form.key.read(cx).value().trim().to_owned();
    let url = match tunnel_address(&form.address.read(cx).value()) {
        Err(bad) => Err(bad.text().into()),
        Ok(_) if key.is_empty() => Err(tr("ui.machines.add.key_empty")),
        Ok(url) => Ok(url),
    };
    cx.notify();
    let url = match url {
        Ok(url) => url,
        Err(error) => {
            form.error = Some(error);
            return;
        }
    };
    let asked = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    form.look = Look::Looking(asked);
    form.error = None;
    let looking = cx.background_executor().spawn(async move {
        let answer = link::look(&url, key.clone());
        let here = answer.as_ref().ok().and_then(|_| service.ask_machine());
        (answer, here.map(|machine| machine.id), url, key)
    });
    cx.spawn_in(window, async move |this, cx| {
        let (answer, here, url, key) = looking.await;
        let _ = this.update_in(cx, |shell, _, cx| {
            let known: Vec<Profile> = machines::all().iter().map(|m| m.profile.clone()).collect();
            let Some(form) = open_form(shell) else {
                return;
            };
            if !matches!(form.look, Look::Looking(id) if id == asked) {
                return;
            }
            form.look = seen(answer, here.as_ref(), url, key, &known);
            cx.notify();
        });
    })
    .detach();
}

fn seen(
    answer: Result<MachineInfo, Trouble>,
    here: Option<&MachineId>,
    url: String,
    key: String,
    known: &[Profile],
) -> Look {
    match answer {
        Err(trouble) => Look::Refused(trouble),
        Ok(machine) => Look::Found(Found {
            in_the_way: already_known(&machine.id, here, known),
            machine,
            url,
            key,
        }),
    }
}

fn add(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let here = shell.store.client.clone();
    let Some(form) = open_form(shell) else {
        return;
    };
    let Look::Found(found) = &form.look else {
        return;
    };
    let called = form.name.read(cx).value().trim().to_owned();
    let profile = Profile {
        id: found.machine.id.clone(),
        name: if called.is_empty() {
            found.machine.name.clone()
        } else {
            called
        },
        url: found.url.clone(),
        os: found.machine.os.clone(),
    };
    let id = profile.id.clone();
    if let Err(error) = machines::add(profile, found.key.clone(), &here) {
        form.error = Some(trf(
            "ui.machines.add.key_not_kept",
            &[("why", error.to_string())],
        ));
        cx.notify();
        return;
    }
    shell.machines.chosen = Some(id);
    shell.machines.dialog = None;
    shell.reload_live(window, cx);
}

// ---------------------------------------------------------------- drawing

pub(super) fn render(form: &Form, cx: &mut Context<Shell>) -> AnyElement {
    let field = |label: &str, input: &Entity<InputState>| {
        div()
            .flex()
            .flex_col()
            .gap_1p5()
            .flex_1()
            .min_w_0()
            .child(section_label(tr(label)))
            .child(Input::new(input).font_family(theme::mono()))
    };
    let lead = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(tr("ui.machines.add.lead"))
        .child(mono_block(selectable(
            "machine-tunnel",
            tr("ui.machines.add.command"),
        )));
    let fields = div()
        .flex()
        .gap_3()
        .child(field("ui.machines.add.address", &form.address))
        .child(field("ui.machines.add.name", &form.name));
    let key = field("ui.machines.add.key", &form.key)
        .flex_none()
        .child(muted(tr("ui.machines.add.key_help")));
    let error = form.error.clone();
    let error = error.map(|text| div().text_color(c(theme::DANGER)).child(text));
    let found = findings(&form.look);
    let warning = matches!(&form.look, Look::Found(found) if found.in_the_way.is_none());
    let warning = warning.then(|| {
        div()
            .p_3()
            .rounded(theme::radius())
            .bg(c(theme::SURFACE_MUTED))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(tr("ui.machines.add.warning"))
    });
    let panel = modal_panel(680.)
        .text_size(theme::text_secondary())
        .child(
            dialog_title(tr("ui.machines.add.title"), close_button(cx))
                .text_size(theme::text_heading()),
        )
        .child(lead)
        .child(fields)
        .child(key)
        .child(zones::unfolding("machine-found", theme::SURFACE, found))
        .children(error)
        .children(warning)
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(cancel_button(cx))
                .child(main_button(form, cx)),
        );
    modal("machine-dialog", panel)
}

fn main_button(form: &Form, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (label, open) = match &form.look {
        Look::NotYet | Look::Refused(_) => ("ui.machines.add.look", true),
        Look::Looking(_) => ("ui.machines.add.looking", false),
        Look::Found(found) => ("ui.machines.add.do", found.in_the_way.is_none()),
    };
    let button = button("machine-dialog-go", tr(label), BtnKind::Primary);
    if open {
        button.on_click(cx.listener(|shell, _, window, cx| go(shell, window, cx)))
    } else {
        disabled_primary(button)
    }
}

/// "What HoneyPot found": one line for each thing looked at.
fn findings(look: &Look) -> Option<Div> {
    let good = |text: SharedString, help: Option<SharedString>| {
        finding(AppIcon::Check, theme::SUCCESS, text, help)
    };
    let bad = |text: SharedString, help: Option<SharedString>| {
        finding(AppIcon::CircleAlert, theme::ACCENT_TEXT_ON_SOFT, text, help)
    };
    let lines = match look {
        Look::NotYet | Look::Looking(_) => return None,
        Look::Found(found) => {
            let name = found.machine.name.clone();
            let answers = trf("ui.machines.add.answers", &[("name", name)]);
            let mut lines = vec![
                good(answers, Some(os_name(&found.machine.os).into())),
                good(tr("ui.machines.add.version"), None),
            ];
            let in_the_way = found.in_the_way.clone();
            lines.extend(in_the_way.map(|text| bad(text.into(), None)));
            lines
        }
        Look::Refused(trouble) => vec![match trouble {
            Trouble::KeyRefused => bad(
                tr("ui.machines.add.key_refused"),
                Some(tr("ui.machines.add.key_refused_help")),
            ),
            Trouble::ServiceTooOld(_) => bad(tr("ui.machines.why.update"), None),
            Trouble::AppTooOld(_) => bad(tr("ui.machines.why.update_app"), None),
            Trouble::Silent | Trouble::OtherMachine(_) => bad(
                tr("ui.machines.add.silent"),
                Some(tr("ui.machines.add.silent_help")),
            ),
        }],
    };
    Some(
        div()
            .flex()
            .flex_col()
            .gap_3()
            .pt_4()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(section_label(tr("ui.machines.add.found")))
            .children(lines),
    )
}

fn finding(
    glyph: AppIcon,
    color: theme::Color,
    text: SharedString,
    help: Option<SharedString>,
) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2p5()
        .child(
            div()
                .pt(px(2.))
                .child(icon_colored(glyph, ICON_SMALL, color)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(text)
                .children(help.map(muted)),
        )
}

/// Demo: the fields are full, and the machine was found (or is `silent`).
pub(super) fn demo(shell: &mut Shell, silent: bool, window: &mut Window, cx: &mut Context<Shell>) {
    open(shell, window, cx);
    let Some(form) = open_form(shell) else {
        return;
    };
    set_text(&form.address, "127.0.0.1:7422", window, cx);
    set_text(&form.name, "tour", window, cx);
    set_text(&form.key, "0123456789abcdef0123456789abcdef", window, cx);
    let machine = MachineInfo {
        id: "demo-tour".into(),
        name: "tour-bureau".into(),
        os: "linux".into(),
    };
    let answer = if silent {
        Err(Trouble::Silent)
    } else {
        Ok(machine)
    };
    let look = seen(answer, None, String::new(), String::new(), &[]);
    form.look = look;
}
