//! Step 2 of the guide: a new root folder, or one that exists. The service then starts on it.
//!
//! A failed start leads back here too, outside the guide ([`choose_again`]).

use std::path::PathBuf;

use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::steps::frame;
use super::{
    Step, agents, back, error_line, footer, go, heading, is_running, mono_meta, note, onward, page,
    scroll, spacer,
};
use crate::app::Shell;
use crate::service_process;
use crate::setup::{self, SetupError};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

#[derive(Default)]
pub(super) struct Choices {
    /// The second card is chosen.
    pub existing: bool,
    error: Option<SharedString>,
    /// The folder set by the guide.
    used: Option<PathBuf>,
}

impl Choices {
    /// The agents of a folder that exists are not ours to name.
    pub fn keeps_agents(&self) -> bool {
        self.existing && self.used.is_some()
    }
}

/// The folder in use: nothing is left to choose.
fn in_use(shell: &Shell) -> Option<PathBuf> {
    let view = shell.global.view.as_ref().filter(|_| is_running(shell));
    view.map(|view| view.active_root.clone())
        .or_else(|| shell.startup.root.used.clone())
}

pub(super) fn summary(shell: &Shell, cx: &App) -> Option<SharedString> {
    let path = in_use(shell).or_else(|| {
        let text = shell.startup.new_path.read(cx).value().to_string();
        (!text.is_empty()).then(|| PathBuf::from(text))
    })?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    // The usual place says more than its path.
    Some(if setup::default_new_root().as_ref() == Some(&path) {
        trf("ui.guide.root.summary_home", &[("name", name)])
    } else {
        name.into()
    })
}

/// Checks or creates the folder. In mock mode nothing is written.
fn prepare(shell: &mut Shell, cx: &App) -> Result<PathBuf, SetupError> {
    let existing = shell.startup.root.existing;
    let input = if existing {
        &shell.startup.existing_path
    } else {
        &shell.startup.new_path
    };
    let text = input.read(cx).value().to_string();
    if !shell.service.is_live() {
        return if existing {
            // Only reads the disk.
            setup::check_existing(&text)
        } else {
            Ok(PathBuf::from(text))
        };
    }
    // Chosen again after a failed start: the agents were not asked there.
    let chosen = agents::team(shell).filter(|_| !shell.startup.choosing);
    let root = if existing {
        setup::check_existing(&text)?
    } else {
        let team = chosen.as_ref().map(|(team, _)| team.clone());
        setup::create_for(&text, &team.unwrap_or_default())?
    };
    let mut on = chosen.as_ref().map(|(_, on)| *on);
    if existing {
        match &chosen {
            Some((team, true)) => {
                if let Some(engine) = &team.concierge {
                    setup::add_concierge(&root, engine)?;
                }
            }
            _ => on = on.filter(|on| !on),
        }
    }
    let layout = service_process::data_layout()
        .ok_or_else(|| SetupError::Io(tr("ui.onboarding.error.no_data_dir").into()))?;
    setup::save_root(&layout, &root, on)?;
    Ok(root)
}

/// The root folder is set: the service starts, and the guide goes on.
fn use_root(shell: &mut Shell, cx: &mut Context<Shell>) {
    let result = prepare(shell, cx);
    let startup = &mut shell.startup;
    match result {
        Ok(root) => {
            startup.root.error = None;
            startup.root.used = Some(root);
            if startup.choosing {
                startup.choosing = false;
            } else {
                startup.ready = true;
                startup.step = Step::Projects;
            }
            shell.service.start();
        }
        Err(e) => startup.root.error = Some(e.message().into()),
    }
    cx.notify();
}

/// The system folder picker; the chosen folder fills the path of the card.
fn browse(existing: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.guide.root.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            let (input, path) = if existing {
                (&shell.startup.existing_path, path)
            } else {
                (&shell.startup.new_path, setup::new_root_in(&path))
            };
            let text = path.display().to_string();
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            shell.startup.root.error = None;
            cx.notify();
        });
    })
    .detach();
}

/// The round mark of a choice.
fn radio(on: bool) -> Div {
    let ring = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .mt(px(2.))
        .size(px(18.))
        .rounded_full()
        .border_2()
        .border_color(c(if on {
            theme::TEXT
        } else {
            theme::BORDER_STRONG
        }));
    if on {
        ring.child(div().size(px(8.)).rounded_full().bg(c(theme::TEXT)))
    } else {
        ring
    }
}

fn choice(shell: &Shell, existing: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let on = shell.startup.root.existing == existing;
    let (id, title, help, input) = if existing {
        (
            "guide-root-existing",
            "ui.guide.root.existing",
            "ui.guide.root.existing_help",
            &shell.startup.existing_path,
        )
    } else {
        (
            "guide-root-new",
            "ui.guide.root.new",
            "ui.guide.root.new_help",
            &shell.startup.new_path,
        )
    };
    let mut words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr(title)),
        )
        .child(
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(help)),
        );
    if on {
        if existing && !shell.startup.choosing {
            words = words.child(muted(tr("ui.guide.root.existing_agents")));
        }
        words = words.child(
            div()
                .pt_2()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(theme::mono())
                        .child(Input::new(input).aria_label(tr("ui.guide.root.pick"))),
                )
                .child(
                    button(
                        "guide-root-browse",
                        tr("ui.guide.root.change"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(move |_, _, window, cx| browse(existing, window, cx))),
                ),
        );
        words = words.children(shell.startup.root.error.clone().map(error_line));
    }
    let card = focusable(
        div()
            .id(id)
            .flex()
            .items_start()
            .gap_3()
            .p_4()
            .rounded(theme::radius())
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(if on { theme::TEXT } else { theme::BORDER }))
            .role(Role::RadioButton)
            .aria_label(tr(title))
            .aria_toggled(if on { Toggled::True } else { Toggled::False }),
    )
    .child(radio(on))
    .child(words);
    if on {
        return card;
    }
    card.cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |shell, _, _, cx| {
            shell.startup.root.existing = existing;
            shell.startup.root.error = None;
            cx.notify();
        }))
}

fn choices(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(choice(shell, false, cx))
        .child(choice(shell, true, cx))
}

fn set(path: &std::path::Path) -> Div {
    card().p_4().child(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(icon_colored(AppIcon::CircleCheck, 18., theme::SUCCESS))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("ui.guide.root.in_use")),
                    )
                    .child(mono_meta(path.display().to_string())),
            ),
    )
}

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let used = in_use(shell);
    let next = onward(tr("ui.guide.next"), BtnKind::Primary);
    let (body, next) = match &used {
        Some(path) => (
            set(path),
            next.on_click(cx.listener(|shell, _, _, cx| go(shell, Step::Projects, cx))),
        ),
        None => (
            choices(shell, cx),
            next.on_click(cx.listener(|shell, _, _, cx| use_root(shell, cx))),
        ),
    };
    let content = div()
        .child(heading(tr("ui.guide.root.title"), tr("ui.guide.root.lead")))
        .child(body)
        .child(note(AppIcon::Refresh, tr("ui.guide.root.sync")));
    let foot = footer()
        .child(back(Step::Agents, cx))
        .child(spacer())
        .child(next);
    frame(shell, content, foot, window, cx)
}

/// After a failed start: the same two cards, on a page of their own.
pub(super) fn choose_again(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let back = tall(button_with_icon(
        "guide-root-back",
        AppIcon::Back,
        tr("ui.guide.back"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.startup.choosing = false;
        shell.startup.root.error = None;
        cx.notify();
    }));
    let next = onward(tr("ui.guide.root.start"), BtnKind::Primary)
        .on_click(cx.listener(|shell, _, _, cx| use_root(shell, cx)));
    let page = page()
        .child(heading(tr("ui.guide.root.title"), tr("ui.guide.root.lead")))
        .child(choices(shell, cx))
        .child(footer().child(back).child(spacer()).child(next));
    scroll("guide-root-again", page)
}
