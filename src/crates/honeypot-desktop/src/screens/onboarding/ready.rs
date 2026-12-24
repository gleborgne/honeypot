//! The last page of the guide: the first task, written in place, with three ideas to start from.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;
use honeypot_core::ProjectId;

use super::steps::frame;
use super::{Step, agents, back, footer, go, heading, leave, note, quiet, spacer};
use crate::app::Shell;
use crate::screens::new_task;
use crate::screens::pickers::{self, GuideMenu, Menu, below, menu_box, menu_row};
use honeypot_client::Links;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

const IDEAS: [&str; 3] = ["visit", "fragile", "tests"];

/// The project of the first task: the one picked, else the first one.
fn project(shell: &Shell) -> Option<ProjectId> {
    let projects = &shell.store.projects;
    let picked = shell.startup.first_project.clone();
    picked
        .filter(|id| projects.iter().any(|p| p.id == *id))
        .or_else(|| projects.first().map(|p| p.id.clone()))
}

fn create(shell: &mut Shell, launch: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let text = shell.startup.first_text.read(cx).value().to_string();
    let Some(project) = project(shell).filter(|_| !text.trim().is_empty()) else {
        return;
    };
    let links = Links {
        projects: vec![project],
        groups: Vec::new(),
    };
    leave(shell, window, cx);
    let first_text = shell.startup.first_text.clone();
    first_text.update(cx, |state, cx| state.set_value("", window, cx));
    new_task::create_from_guide(shell, links, text, launch, window, cx);
}

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let title = div()
        .flex()
        .items_center()
        .gap_4()
        .child(
            img(honeypot_ui::logo::large_logo())
                .flex_none()
                .size(px(92.)),
        )
        .child(heading(tr("ui.guide.ready.title"), tr("ui.guide.ready.lead")).flex_1());
    let mut content = div().child(title);
    content = match project(shell) {
        Some(project) => {
            let form = content.child(form(shell, &project, cx));
            let form = if agents::can_work() {
                form
            } else {
                form.child(note(AppIcon::Info, tr("ui.guide.ready.no_agent")))
            };
            form.child(ideas(cx))
        }
        None => content.child(no_project(cx)),
    };
    let foot = footer()
        .child(back(Step::Tastes, cx))
        .child(spacer())
        .child(
            quiet("guide-board", tr("ui.guide.ready.board"))
                .on_click(cx.listener(|shell, _, window, cx| leave(shell, window, cx))),
        );
    frame(shell, content, foot, window, cx)
}

fn no_project(cx: &mut Context<Shell>) -> Div {
    card()
        .p_4()
        .gap_3()
        .child(div().child(tr("ui.guide.ready.no_project")))
        .child(
            div().flex().child(
                button_with_icon(
                    "guide-add-project",
                    AppIcon::FolderAdd,
                    tr("ui.guide.ready.add_project"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|shell, _, _, cx| go(shell, Step::Projects, cx))),
            ),
        )
}

fn form(shell: &Shell, project: &ProjectId, cx: &mut Context<Shell>) -> Div {
    let text = &shell.startup.first_text;
    let empty = text.read(cx).value().trim().is_empty();
    let save = tall(button(
        "guide-create",
        tr("ui.guide.ready.create"),
        BtnKind::Secondary,
    ));
    let start = tall(button_with_icon(
        "guide-create-launch",
        AppIcon::Play,
        tr("ui.guide.ready.launch"),
        BtnKind::Primary,
    ));
    let save = if empty {
        disabled(save)
    } else {
        save.on_click(cx.listener(|shell, _, window, cx| create(shell, false, window, cx)))
    };
    let start = if empty || !agents::can_work() {
        disabled(start)
    } else {
        start.on_click(cx.listener(|shell, _, window, cx| create(shell, true, window, cx)))
    };
    card()
        .p_4()
        .gap_3()
        .child(Textarea::new(text).aria_label(tr("ui.guide.ready.lead")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(muted(tr("ui.guide.ready.project")))
                .child(project_select(shell, project, cx))
                .child(spacer())
                .child(save)
                .child(start),
        )
}

fn project_select(shell: &Shell, current: &ProjectId, cx: &mut Context<Shell>) -> Div {
    let menu = Menu::Guide(GuideMenu::Project);
    let open = shell.open_menu == Some(menu);
    let name = shell.store.project_name(current);
    let field = pickers::select("guide-project", tr("ui.guide.ready.project"), name, open)
        .w(px(220.))
        .on_click(cx.listener(move |shell, _, _, cx| pickers::toggle(shell, menu, cx)));
    let list = open.then(|| {
        let mut list = menu_box("guide-projects");
        for project in &shell.store.projects {
            let id = project.id.clone();
            let name = shell.store.project_name(&id);
            let row = menu_row(
                format!("guide-project-{id}"),
                name,
                String::new(),
                id == *current,
            );
            list = list.child(row.on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                shell.startup.first_project = Some(id.clone());
                cx.notify();
            })));
        }
        below(list, false)
    });
    div().relative().child(field).children(list)
}

fn ideas(cx: &mut Context<Shell>) -> Div {
    let mut rows = card();
    for (place, idea) in IDEAS.into_iter().enumerate() {
        let text = |part: &str| tr(&format!("ui.guide.idea.{idea}.{part}"));
        let row = focusable(
            div()
                .id(SharedString::from(format!("guide-idea-{idea}")))
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_3()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(text("title"))
                .hover(|s| s.bg(c(theme::SURFACE_SOFT))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(text("title")))
                .child(muted(text("help"))),
        )
        .child(icon_colored(
            AppIcon::ChevronRight,
            ICON,
            theme::TEXT_SUBTLE,
        ))
        .on_click(cx.listener(move |shell, _, window, cx| {
            let words = tr(&format!("ui.guide.idea.{idea}.text"));
            let first_text = shell.startup.first_text.clone();
            first_text.update(cx, |state, cx| {
                state.set_value(words, window, cx);
                state.focus(window, cx);
            });
            cx.notify();
        }));
        rows = rows.child(if place > 0 {
            row.border_t_1().border_color(c(theme::BORDER))
        } else {
            row
        });
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(section_label(tr("ui.guide.ready.ideas")))
        .child(rows)
}
