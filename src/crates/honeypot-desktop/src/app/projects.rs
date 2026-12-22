//! The project filter of the header: its menu, adding, choosing and leaving a project.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::Shell;
use crate::screens::settings;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};

impl Shell {
    /// Opens the project switcher menu and reads what it offers to add.
    pub fn open_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu = true;
        self.load_addable_projects(window, cx);
        cx.notify();
    }

    /// Reads the projects of the root folder not added yet (shown in the project menu).
    fn load_addable_projects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.call(
            window,
            cx,
            |client| client.addable_projects(),
            |shell, list, _, cx| {
                shell.addable_projects = list;
                cx.notify();
            },
        );
    }

    /// Adds a project of the root folder, then filters on it.
    fn add_project(&mut self, project: ProjectId, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu = false;
        let id = project.clone();
        self.call(
            window,
            cx,
            move |client| client.add_project(&id),
            move |shell, (), window, cx| {
                shell.addable_projects.retain(|p| p != &project);
                shell.set_project(Some(project), window, cx);
            },
        );
    }

    /// After a project left HoneyPot: leaves its filter and reads the lists again.
    pub fn forget_project(
        &mut self,
        project: &ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project.as_ref() == Some(project) {
            self.project = None;
        }
        self.load_addable_projects(window, cx);
        self.enter_route(window, cx);
        cx.notify();
    }

    pub fn set_project(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if project != self.project
            && settings::hold(self, settings::Pending::Project(project.clone()), cx)
        {
            self.project_menu = false;
            return;
        }
        self.project = project;
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// The project filter, with its menu under it when open. `right`: the menu keeps to the
    /// right edge of the button.
    pub fn project_filter(&mut self, right: bool, cx: &mut Context<Self>) -> Div {
        let label: SharedString = match &self.project {
            Some(p) => self.store.project_name(p).into(),
            None => tr("ui.header.all_projects"),
        };
        let button = div()
            .id("project-switcher")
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
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.project_menu {
                    this.project_menu = false;
                    cx.notify();
                } else {
                    this.open_project_menu(window, cx);
                }
            }))
            .child(icon(AppIcon::Filter, ICON_SMALL))
            .child(div().min_w_0().truncate().child(label.clone()))
            .child(icon(AppIcon::ChevronDown, ICON_SMALL));
        let menu = self.project_menu.then(|| {
            let place = div().absolute().top(px(46.));
            let place = if right {
                place.right_0()
            } else {
                place.left_0()
            };
            deferred(place.child(self.project_menu_view(cx)))
        });
        div()
            .relative()
            .flex_none()
            .child(with_tooltip(focusable(button), label))
            .children(menu)
    }

    fn project_menu_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut menu = div()
            .id("project-menu")
            .occlude()
            .w(px(280.))
            .max_h(px(480.))
            .overflow_y_scroll()
            .p_1()
            .flex()
            .flex_col()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .rounded(theme::radius_menu())
            .shadow_lg();
        let row =
            |id: SharedString, label: SharedString, sub: Option<SharedString>, selected: bool| {
                let row = div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py(px(6.))
                    .rounded(theme::radius_small())
                    .text_size(px(theme::TEXT_SECONDARY))
                    .cursor_pointer()
                    .role(Role::MenuItem)
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(div().flex_1().min_w_0().child(label));
                let mut row = focusable(row);
                if let Some(sub) = sub {
                    row = row.child(
                        div()
                            .text_size(px(theme::TEXT_META))
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(sub),
                    );
                }
                if selected {
                    row = row
                        .bg(c(theme::SURFACE_MUTED))
                        .font_weight(FontWeight::SEMIBOLD);
                }
                row
            };
        menu = menu.child(
            row(
                "pm-all".into(),
                tr("ui.header.all_projects"),
                None,
                self.project.is_none(),
            )
            .on_click(cx.listener(|this, _, window, cx| this.set_project(None, window, cx))),
        );
        for project in self.store.projects.clone() {
            let id = project.id.clone();
            let selected = self.project.as_ref() == Some(&id);
            menu = menu.child(
                row(
                    format!("pm-{id}").into(),
                    settings::project_name(self, &id).into(),
                    Some(trn("ui.header.active_tasks", project.active_tasks)),
                    selected,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_project(Some(id.clone()), window, cx)
                })),
            );
        }
        if !self.addable_projects.is_empty() {
            menu = menu.child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(tr("ui.header.add_project")),
            );
        }
        for project in self.addable_projects.clone() {
            menu = menu.child(
                row(
                    format!("pa-{project}").into(),
                    project.to_string().into(),
                    None,
                    false,
                )
                .child(icon(AppIcon::Plus, ICON_SMALL))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_project(project.clone(), window, cx)
                })),
            );
        }
        menu.child(div().my_1().h(px(1.)).bg(c(theme::BORDER)))
            .child(
                row("pm-new".into(), tr("ui.project.menu_new"), None, false)
                    .child(icon(AppIcon::Plus, ICON_SMALL))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.project_menu = false;
                        settings::open_create(this, window, cx)
                    })),
            )
    }
}
