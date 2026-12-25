//! Where a new task goes: this computer or one of the other machines. Shown once there is
//! another machine.

use super::*;
use crate::app::Route;
use crate::screens::pickers::{Menu, below, menu_box, toggle};
use crate::store::Away;
use honeypot_view::machine_projects::same_projects;
use honeypot_view::machines;
use jiff::Timestamp;

/// Its machine does not answer: the task cannot be made there now.
pub(super) fn blocked(shell: &Shell) -> bool {
    chosen(shell).is_some_and(|away| !away.is_ready())
}

fn chosen(shell: &Shell) -> Option<&Away> {
    let id = shell.new_task.machine.as_ref()?;
    shell.store.machine(id)
}

/// What is wrong with the chosen machine.
pub(super) fn trouble(shell: &Shell) -> Option<Div> {
    let away = chosen(shell)?;
    let text = machines::trouble_line(away.name(), &away.view, Timestamp::now())?;
    Some(
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(theme::text_secondary())
            .child(icon(AppIcon::Unplug, ICON_SMALL))
            .child(div().min_w_0().child(text)),
    )
}

/// The chosen machine has no project: what to do there, where the projects are chosen.
pub(super) fn no_project(shell: &Shell) -> Option<Div> {
    let side = &chosen(shell)?.side;
    let empty = side.projects_known && side.projects.is_empty() && side.tree.groups.is_empty();
    // On several lines rather than under the next field.
    empty.then(|| muted(tr("ui.machines.page.no_projects")).w_full().min_w_0())
}

/// A field under its name.
pub(super) fn labelled(name: &str, field: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(section_label(tr(name)))
        .child(field)
}

/// The button that says where, with its menu. `None`: there is only this computer.
pub(super) fn field(shell: &Shell, scope: &[ProjectId], cx: &mut Context<Shell>) -> Option<Div> {
    if shell.store.away.is_empty() {
        return None;
    }
    let (name, mark): (SharedString, _) = match chosen(shell) {
        Some(away) if away.is_ready() => (away.name().to_owned().into(), AppIcon::Server),
        Some(away) => (away.name().to_owned().into(), AppIcon::Unplug),
        None => (tr("ui.machines.this"), AppIcon::Laptop),
    };
    let open = shell.open_menu == Some(Menu::Where);
    let button = focusable(
        div()
            .id("new-where")
            .flex()
            .h(px(TALL))
            .max_w(px(240.))
            .px(px(12.))
            .items_center()
            .gap_2()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{} : {name}", tr("ui.machines.where")))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .child(icon(mark, ICON_SMALL))
            .child(div().min_w_0().truncate().child(name))
            .child(icon(AppIcon::ChevronDown, ICON_SMALL)),
    )
    .on_click(cx.listener(|this, _, _, cx| toggle(this, Menu::Where, cx)));
    let menu = open.then(|| below(menu(shell, scope, cx), false));
    Some(div().relative().flex_none().child(button).children(menu))
}

fn menu(shell: &Shell, scope: &[ProjectId], cx: &mut Context<Shell>) -> Stateful<Div> {
    let now = Timestamp::now();
    let here = Line {
        id: None,
        mark: AppIcon::Laptop,
        name: tr("ui.machines.this"),
        why: tr("ui.machines.where.here"),
        free: machines::places(&shell.store.counters).free(),
        open: true,
    };
    let mut list = menu_box("where-menu")
        .w(px(480.))
        .child(line(shell, here, cx));
    for away in &shell.store.away {
        let refused = machines::why_not(&away.view, now);
        let from = shell.new_task.side(&shell.store).known();
        let there = same_projects(scope, from, away.side.known()).len();
        let open = refused.is_none();
        let why = refused
            .unwrap_or_else(|| machines::where_line(&away.machine.profile.os, scope.len(), there));
        let silent = machines::look(&away.view) == machines::Look::Silent;
        let one = Line {
            id: Some(away.id().clone()),
            mark: if silent {
                AppIcon::Unplug
            } else {
                AppIcon::Server
            },
            name: away.name().to_owned().into(),
            why: why.into(),
            free: machines::places(&away.side.counters)
                .free()
                .filter(|_| open),
            open,
        };
        list = list.child(line(shell, one, cx));
    }
    let manage = focusable(
        div()
            .id("where-manage")
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .px_3()
            .py(px(9.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::MenuItem)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .text_size(theme::text_secondary())
            .child(icon(AppIcon::Tune, ICON_SMALL))
            .child(tr("ui.machines.where.manage")),
    )
    .on_click(cx.listener(|this, _, window, cx| {
        this.open_menu = None;
        // What was written stays for the next time.
        close(this);
        this.go(Route::Machines, window, cx);
    }));
    list.child(div().h(px(1.)).flex_none().my_1().bg(c(theme::BORDER)))
        .child(manage)
}

/// One machine of the menu.
struct Line {
    id: Option<MachineId>,
    mark: AppIcon,
    name: SharedString,
    /// Its system and whether the project is there, or why it cannot be chosen.
    why: SharedString,
    free: Option<String>,
    open: bool,
}

fn line(shell: &Shell, line: Line, cx: &mut Context<Shell>) -> Stateful<Div> {
    let on = shell.new_task.machine == line.id;
    let id = line.id.as_ref();
    let id = id.map_or("here".to_owned(), ToString::to_string);
    let color = if line.open {
        theme::TEXT
    } else {
        theme::TEXT_SUBTLE
    };
    let name = div()
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .child(line.name.clone());
    let name = if line.id.is_some() {
        name.font_family(theme::mono())
    } else {
        name
    };
    let label = format!("{}. {}", line.name, line.why);
    let mark = div()
        .flex_none()
        .pt(px(2.))
        .child(icon_colored(line.mark, ICON_SMALL, color));
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(name)
        .child(muted(line.why));
    let free = line.free.map(|free| {
        div()
            .flex_none()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(free)
    });
    let tick = div()
        .flex_none()
        .w(px(ICON_SMALL))
        .children(on.then(|| icon(AppIcon::Check, ICON_SMALL)));
    let view = div()
        .id(SharedString::from(format!("where-{id}")))
        .flex()
        .flex_none()
        .items_start()
        .gap_3()
        .px_3()
        .py(px(9.))
        .rounded(theme::radius_small())
        .role(Role::MenuItem)
        .aria_label(label)
        .text_size(theme::text_secondary())
        .text_color(c(color))
        .child(mark)
        .child(words)
        .children(free)
        .child(tick);
    let view = if on {
        view.bg(c(theme::SURFACE_MUTED))
    } else {
        view
    };
    if !line.open {
        return view;
    }
    let machine = line.id;
    focusable(view.cursor_pointer())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_menu = None;
            go_to(this, machine.clone());
            cx.notify();
        }))
}

/// Another machine is chosen: the project stays when that machine has it too.
fn go_to(shell: &mut Shell, machine: Option<MachineId>) {
    let st = &mut shell.new_task;
    if st.machine == machine {
        return;
    }
    let from = st.side(&shell.store);
    let scope = st.links.scope(&from.tree);
    let to = shell.store.side(machine.as_ref());
    let kept = same_projects(&scope, from.known(), to.known());
    st.machine = machine;
    st.links_chosen = !kept.is_empty();
    st.links = kept.into();
    st.options.reset();
    st.notice = None;
    st.fill(&shell.store);
}

/// Demo: another machine is chosen, and `menu`: the list of the machines is open.
pub fn demo(shell: &mut Shell, menu: bool) {
    let first = shell.store.away.first().map(|away| away.id().clone());
    go_to(shell, first);
    shell.open_menu = menu.then_some(Menu::Where);
}

/// Demo: another machine works on a project whose commits are not all online, or on several.
pub fn demo_code(shell: &mut Shell, several: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let projects: &[&str] = if several {
        &["site-web", "inwink-front", "api-events"]
    } else {
        &["site-web"]
    };
    let st = &mut shell.new_task;
    // Demo data, like the mock's tasks (not UI text).
    let text = "Trier les sessions par heure de début, puis par salle.".to_owned();
    st.text.set_value(text, window, cx);
    st.links = projects
        .iter()
        .map(|id| ProjectId::from(*id))
        .collect::<Vec<_>>()
        .into();
    st.links_chosen = true;
    // An agent alone: nothing to send online at the end, so every repository will do.
    st.launcher = several.then(|| "agent:dev".to_owned());
    demo(shell, false);
}
