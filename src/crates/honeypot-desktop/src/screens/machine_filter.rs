//! Which machine the lists show: every one, this computer, or one of the others. The button is
//! there once there is another machine.

use gpui_kit::*;
use honeypot_core::MachineId;

use crate::app::Shell;
use crate::screens::pickers::{Menu, below, menu_box, toggle};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Board;
use honeypot_view::machines::{self, Look};
use honeypot_view::task_filter::keep_only;

/// The machines whose tasks are shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Shown {
    #[default]
    All,
    Here,
    On(MachineId),
}

/// What is chosen. A machine that left the app hides nothing.
pub fn shown(shell: &Shell) -> Shown {
    match &shell.filter.machine {
        Shown::On(id) if shell.store.machine(id).is_none() => Shown::All,
        Shown::Here if shell.store.away.is_empty() => Shown::All,
        chosen => chosen.clone(),
    }
}

/// Some tasks are hidden because of their machine.
pub fn is_on(shell: &Shell) -> bool {
    shown(shell) != Shown::All
}

/// The name of what is chosen; `None`: every machine.
pub fn name(shell: &Shell) -> Option<SharedString> {
    match shown(shell) {
        Shown::All => None,
        Shown::Here => Some(tr("ui.machines.this")),
        Shown::On(id) => {
            let away = shell.store.machine(&id)?;
            Some(away.name().to_owned().into())
        }
    }
}

/// The board with only the tasks of the chosen machine.
pub fn keep(shell: &Shell, board: Board) -> Board {
    let shown = shown(shell);
    if shown == Shown::All {
        return board;
    }
    let on = |away: Option<&crate::store::Away>| match (&shown, away) {
        (Shown::On(id), Some(away)) => away.id() == id,
        (Shown::Here, None) => true,
        _ => false,
    };
    keep_only(
        board,
        |task| on(shell.store.place(&task.id)),
        |proposal| on(shell.store.asker(&proposal.id)),
    )
}

/// The button with its menu. `None`: there is only this computer.
pub fn button(shell: &Shell, right: bool, cx: &mut Context<Shell>) -> Option<Div> {
    if shell.store.away.is_empty() {
        return None;
    }
    let label = name(shell).unwrap_or_else(|| tr("ui.machines.filter.all"));
    let open = shell.open_menu == Some(Menu::Machines);
    let button = div()
        .id("machine-filter")
        .flex()
        .max_w(px(260.))
        .h(px(40.))
        .px(px(13.))
        .items_center()
        .gap_2()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .bg(c(theme::SURFACE))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_expanded(open)
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(|this, _, _, cx| toggle(this, Menu::Machines, cx)))
        .child(icon(AppIcon::Server, ICON_SMALL))
        .child(div().min_w_0().truncate().child(label.clone()))
        .child(icon(AppIcon::ChevronDown, ICON_SMALL));
    let menu = open.then(|| below(menu(shell, cx), right));
    Some(
        div()
            .relative()
            .flex_none()
            .child(with_tooltip(focusable(button), label))
            .children(menu),
    )
}

fn menu(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let chosen = shown(shell);
    let mut lines = vec![
        (
            Shown::All,
            AppIcon::Server,
            tr("ui.machines.filter.all"),
            false,
        ),
        (Shown::Here, AppIcon::Laptop, tr("ui.machines.this"), false),
    ];
    for away in &shell.store.away {
        let sign = match machines::look(&away.view) {
            Look::Silent => AppIcon::Unplug,
            _ => AppIcon::Server,
        };
        let name = away.name().to_owned().into();
        lines.push((Shown::On(away.id().clone()), sign, name, true));
    }
    let mut list = menu_box("machine-filter-menu")
        .w(px(280.))
        .aria_label(tr("ui.machines.filter.menu"));
    for (ix, (shown, sign, name, mono)) in lines.into_iter().enumerate() {
        let on = shown == chosen;
        let text = div().flex_1().min_w_0().truncate().child(name.clone());
        let text = if mono {
            text.font_family(theme::mono())
        } else {
            text
        };
        let line = div()
            .id(("machine-filter-line", ix))
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(TALL))
            .px_3()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::MenuItem)
            .aria_label(name)
            .text_size(theme::text_secondary())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(icon(sign, ICON_SMALL))
            .child(text)
            .children(on.then(|| icon(AppIcon::Check, ICON_SMALL)));
        let line = if on {
            line.bg(c(theme::SURFACE_MUTED))
        } else {
            line
        };
        list = list.child(focusable(line).on_click(cx.listener(move |this, _, _, cx| {
            this.open_menu = None;
            this.filter.machine = shown.clone();
            cx.notify();
        })));
    }
    list
}
