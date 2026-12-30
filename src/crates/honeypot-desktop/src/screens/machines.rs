//! Configuration → Machines: the computers the agents can work on, what each one has, and its link
//! to this app. A machine is added, named and removed here; its own settings are made there.

mod add;
mod dialogs;

use gpui_kit::*;
use honeypot_client::ProjectSummary;
use honeypot_client::link::LinkView;
use honeypot_core::MachineId;

use crate::app::Shell;
use crate::store::{Away, Side};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::machines::{self, Look};

pub use dialogs::{close_dialog, render_dialog};

/// The table needs more room than the forms of the other pages.
const PAGE_WIDTH: f32 = 1200.;
/// The share of each column of the table.
const COLUMNS: [f32; 5] = [0.27, 0.22, 0.16, 0.22, 0.13];

#[derive(Default)]
pub struct MachinesPage {
    /// The machine whose detail is shown; the first one until the human chooses.
    chosen: Option<MachineId>,
    dialog: Option<dialogs::Dialog>,
}

pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let add = tall(button_with_icon(
        "machine-add",
        AppIcon::Plus,
        tr("ui.machines.add.open"),
        BtnKind::Primary,
    ))
    .on_click(cx.listener(|shell, _, window, cx| add::open(shell, window, cx)));
    let title = div()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(page_title(tr("ui.machines.page.title")))
                .child(muted(tr("ui.machines.page.lead"))),
        )
        .child(add);
    let store = &shell.store;
    let chosen = shell.machines.chosen.as_ref();
    let chosen = chosen
        .and_then(|id| store.machine(id))
        .or(store.away.first());
    let page = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_5()
        .w_full()
        .max_w(px(PAGE_WIDTH))
        .p_6()
        .child(title)
        .child(table(shell, chosen.map(Away::id), cx))
        .children(chosen.map(|away| detail(away, cx)));
    div()
        .id("machines")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page)
        .into_any_element()
}

// ---------------------------------------------------------------- the table

fn table(shell: &Shell, chosen: Option<&MachineId>, cx: &mut Context<Shell>) -> Div {
    let store = &shell.store;
    let names = [
        "ui.machines.page.column.machine",
        "ui.machines.page.column.state",
        "ui.machines.page.column.at_work",
        "ui.machines.page.column.tools",
        "ui.machines.page.column.projects",
    ];
    let head = cells(names.map(|key| div().child(tr(key))))
        .py(px(11.))
        .bg(c(theme::SURFACE_SOFT))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT_SUBTLE));
    let here = line(
        AppIcon::Laptop,
        div()
            .font_weight(FontWeight::MEDIUM)
            .child(tr("ui.machines.this")),
        machines::os_name(std::env::consts::OS),
        state(None),
        store,
    );
    let others = store.away.iter().map(|away| {
        let id = away.id().clone();
        let on = chosen == Some(&id);
        let label = format!("{}. {}", away.name(), machines::state_word(&away.view));
        let row = line(
            mark(away),
            div()
                .font_family(theme::mono())
                .truncate()
                .child(away.name().to_owned()),
            machines::os_name(&away.machine.profile.os),
            state(Some(&away.view)),
            &away.side,
        );
        let row = row
            .id(SharedString::from(format!("machine-{id}")))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(on)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)));
        let row = if on {
            row.bg(c(theme::SURFACE_MUTED))
        } else {
            row
        };
        focusable(row).on_click(cx.listener(move |shell, _, _, cx| {
            shell.machines.chosen = Some(id.clone());
            cx.notify();
        }))
    });
    div()
        .flex()
        .flex_col()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .overflow_hidden()
        .child(head)
        .child(here)
        .children(others)
}

fn cells(cells: [Div; 5]) -> Div {
    let cells = cells.into_iter().zip(COLUMNS);
    div()
        .flex()
        .items_center()
        .px_4()
        .children(cells.map(|(cell, share)| cell.w(relative(share)).min_w_0().pr_3()))
}

fn line(glyph: AppIcon, name: Div, os: String, state: Div, side: &Side) -> Div {
    let unknown = || tr("ui.machines.page.unknown").to_string();
    let places = machines::places(&side.counters);
    let at_work = (places.total > 0).then(|| places.at_work());
    // Nothing was ever read of it: no number rather than a wrong one.
    let projects = side.projects_known.then(|| side.projects.len().to_string());
    let machine = div()
        .flex()
        .items_center()
        .gap_3()
        .child(icon(glyph, ICON))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(name)
                .child(muted(os)),
        );
    cells([
        machine,
        state,
        div().child(at_work.unwrap_or_else(unknown)),
        div().child(machines::tools(&side.accounts).unwrap_or_else(unknown)),
        div().child(projects.unwrap_or_else(unknown)),
    ])
    .py(px(12.))
    .border_t_1()
    .border_color(c(theme::BORDER))
    .text_size(theme::text_secondary())
}

fn mark(away: &Away) -> AppIcon {
    match machines::look(&away.view) {
        Look::Silent => AppIcon::Unplug,
        Look::Ready | Look::ToFix => AppIcon::Server,
    }
}

/// `None`: this computer, always there.
fn state(view: Option<&LinkView>) -> Div {
    let look = view.map_or(Look::Ready, machines::look);
    let word = view.map_or_else(
        || tr("ui.machines.state.ready").to_string(),
        machines::state_word,
    );
    let sign = match look {
        Look::Ready => status_dot(Some(theme::SUCCESS)),
        Look::Silent => status_dot(None),
        Look::ToFix => div().child(icon_colored(
            AppIcon::CircleAlert,
            ICON_SMALL,
            theme::ACCENT_TEXT_ON_SOFT,
        )),
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(sign)
        .child(div().min_w_0().child(word))
}

// ---------------------------------------------------------------- one machine

fn detail(away: &Away, cx: &mut Context<Shell>) -> Div {
    let (id, name) = (away.id().clone(), away.name().to_owned());
    let rename = icon_button(
        "machine-rename",
        AppIcon::Edit,
        tr("ui.machines.page.rename"),
        IconBtnKind::Ghost,
    )
    .on_click({
        let (id, name) = (id.clone(), name.clone());
        cx.listener(move |shell, _, window, cx| {
            dialogs::rename(shell, id.clone(), name.clone(), window, cx)
        })
    });
    let remove = button(
        "machine-remove",
        tr("ui.machines.page.remove"),
        BtnKind::Danger,
    )
    .on_click({
        let name = name.clone();
        cx.listener(move |shell, _, _, cx| dialogs::remove(shell, id.clone(), name.clone(), cx))
    });
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon(mark(away), ICON))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme::mono())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(theme::text_heading())
                .child(name),
        )
        .child(rename)
        .child(div().flex_1())
        .child(remove);
    div()
        .flex()
        .flex_col()
        .gap_5()
        .p_5()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(head)
        .children(trouble(away, cx))
        .child(
            div()
                .flex()
                .gap_8()
                .child(projects(&away.side).flex_1().min_w_0())
                .child(link(away).flex_1().min_w_0()),
        )
}

/// What is wrong with it, and what the person can do.
fn trouble(away: &Away, cx: &mut Context<Shell>) -> Option<Div> {
    let now = jiff::Timestamp::now();
    let line = machines::trouble_line(away.name(), &away.view, now)?;
    let help = machines::trouble_help(&away.view);
    Some(super::machine_notice::band(
        line.into(),
        help.into_iter().map(Into::into).collect(),
        away,
        "machine-retry",
        cx,
    ))
}

fn projects(side: &Side) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.machines.page.projects")));
    if side.projects.is_empty() {
        return list.child(muted(tr(if side.projects_known {
            "ui.machines.page.no_projects"
        } else {
            "ui.machines.page.projects_unknown"
        })));
    }
    for project in &side.projects {
        list = list.child(project_line(project, side));
    }
    list
}

fn project_line(project: &ProjectSummary, side: &Side) -> Div {
    let folders = project.folders.iter().map(|folder| {
        div()
            .truncate()
            .font_family(theme::mono())
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(folder.clone())
    });
    div()
        .flex()
        .items_baseline()
        .gap_4()
        .py_2()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_secondary())
        .child(
            div()
                .flex_none()
                .w(px(150.))
                .truncate()
                .child(side.project_name(&project.id)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_1()
                .min_w_0()
                .children(folders),
        )
}

fn link(away: &Away) -> Div {
    let total = machines::places(&away.side.counters).total;
    let places = (total > 0).then(|| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(section_label(tr("ui.machines.page.places")))
            .child(muted(trf(
                "ui.machines.page.places_help",
                &[("total", total.to_string())],
            )))
    });
    let fact = |glyph, text: &str, under: Div| {
        div()
            .flex()
            .items_start()
            .gap_3()
            .text_size(theme::text_secondary())
            .child(div().pt(px(2.)).child(icon(glyph, ICON_SMALL)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(tr(text))
                    .child(under),
            )
    };
    let address = away.machine.profile.url.trim_start_matches("http://");
    div()
        .flex()
        .flex_col()
        .gap_4()
        .children(places)
        .child(section_label(tr("ui.machines.page.link")))
        .child(fact(
            AppIcon::Private,
            "ui.machines.page.tunnel",
            muted(address.to_owned()).font_family(theme::mono()),
        ))
        .child(fact(
            AppIcon::Clock,
            "ui.machines.page.keeps",
            muted(tr("ui.machines.page.keeps_help")),
        ))
}

/// Demo: a dialog of the page is open.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let first = shell.store.away.first();
    let Some((id, called)) = first.map(|a| (a.id().clone(), a.name().to_owned())) else {
        return;
    };
    match name {
        "machines-rename" => dialogs::rename(shell, id, called, window, cx),
        "machines-remove" => dialogs::remove(shell, id, called, cx),
        _ => add::demo(shell, name.ends_with("-silent"), window, cx),
    }
}
