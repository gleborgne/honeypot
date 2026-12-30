//! The projects of every machine in one table, once there are several: where each is online, and
//! which machines have it. The rules are in [`honeypot_view::machine_projects`].

use gpui_kit::*;
use honeypot_core::MachineId;
use honeypot_view::machine_projects::{self, Row};
use honeypot_view::machines::{self, Look};

use super::mono_meta;
use crate::app::Shell;
use crate::screens::project_sheet;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

const COLUMNS: [f32; 3] = [0.32, 0.36, 0.32];

pub(super) fn table(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let store = &shell.store;
    let away: Vec<_> = (store.away.iter())
        .map(|away| (away.id().clone(), away.side.known()))
        .collect();
    let rows = machine_projects::rows(store.known(), &away);
    let names = [
        "ui.machines.projects.column.project",
        "ui.machines.projects.column.online",
        "ui.machines.projects.column.machines",
    ];
    let head = cells(names.map(|key| div().child(tr(key))))
        .py(px(11.))
        .rounded_t(theme::radius())
        .bg(c(theme::SURFACE_SOFT))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT_SUBTLE));
    let rows: Vec<_> = rows.into_iter().map(|row| line(shell, row, cx)).collect();
    div()
        .flex()
        .flex_col()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .overflow_hidden()
        .child(head)
        .children(rows)
}

fn cells(cells: [Div; 3]) -> Div {
    let cells = cells.into_iter().zip(COLUMNS);
    div()
        .flex()
        .items_center()
        .px_4()
        .children(cells.map(|(cell, share)| cell.w(relative(share)).min_w_0().pr_3()))
}

/// A project of this computer opens its page; the others are settled on their machine.
fn line(shell: &Shell, row: Row, cx: &mut Context<Shell>) -> AnyElement {
    let name = div()
        .flex()
        .flex_col()
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(row.name.clone()),
        )
        .children(row.note.map(muted));
    let sheet = row.home.as_ref();
    let sheet = sheet.map(|id| project_sheet::sheet_button(shell, id, "settings", cx));
    let name = div()
        .flex()
        .items_center()
        .gap_3()
        .children(sheet)
        .child(name.flex_1().min_w_0());
    let online = if row.online.is_empty() {
        muted(row.no_online)
    } else {
        let addresses = row.online.into_iter();
        div().flex().flex_col().children(addresses.map(mono_meta))
    };
    let machines = row.machines.iter().map(|id| badge(shell, id.as_ref()));
    let machines = div().flex().flex_wrap().gap_2().children(machines);
    let view = cells([name, online, machines])
        .py(px(12.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_secondary());
    let Some(id) = row.home else {
        return view.into_any_element();
    };
    let view = view
        .id(SharedString::from(format!("project-row-{id}")))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(row.name)
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)));
    focusable(view)
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.set_project(Some(id.clone()), window, cx);
        }))
        .into_any_element()
}

/// `None`: this computer.
fn badge(shell: &Shell, machine: Option<&MachineId>) -> Div {
    let away = machine.and_then(|id| shell.store.machine(id));
    let silent = away.is_some_and(|away| machines::look(&away.view) == Look::Silent);
    let (mark, name) = match away {
        None => (AppIcon::Laptop, tr("ui.machines.this")),
        Some(away) if silent => (AppIcon::Unplug, away.name().to_owned().into()),
        Some(away) => (AppIcon::Server, away.name().to_owned().into()),
    };
    let color = if silent {
        theme::TEXT_SUBTLE
    } else {
        theme::TEXT
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .px_2()
        .py(px(3.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .text_size(theme::text_meta())
        .text_color(c(color))
        .child(icon_colored(mark, ICON_SMALL, color))
        .child(name)
}
