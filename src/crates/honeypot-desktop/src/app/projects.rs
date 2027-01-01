//! The filter of the tasks by group or by project: its menu, adding, choosing and leaving a
//! project. The pages of the Configuration use it too, with the projects only.

use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId};

use super::{NavTarget, Shell};
use crate::screens::link_picker::{self, foldable, mark, picked, size_hint, tree_menu, tree_row};
use crate::screens::pickers::menu_title;
use crate::screens::settings;
use honeypot_client::Links;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::motion::{MENU, appear};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_picker::{self, Pick, Unfolded};
use honeypot_view::project_tree::Node;

impl Shell {
    /// What the filter is set on, when it still exists.
    fn filter_node(&self) -> Option<Node> {
        let group = self.group.as_ref();
        let group = group.filter(|id| self.store.tree.name(id).is_some());
        let project = || self.project.clone().map(Node::Project);
        group.cloned().map(Node::Group).or_else(project)
    }

    /// What a task is linked to when it passes the filter; `None`: every task does.
    pub fn only(&self) -> Option<Links> {
        let node = self.filter_node()?;
        Some(project_picker::covered_by(&self.store.tree, &node))
    }

    /// The name of the group or of the project the filter is set on.
    pub fn filter_name(&self) -> Option<String> {
        match self.filter_node()? {
            Node::Group(id) => self.store.tree.name(&id).map(str::to_owned),
            Node::Project(id) => Some(self.store.project_name(&id)),
            _ => None,
        }
    }

    /// The links of a task created while the filter is set.
    pub(crate) fn filter_links(&self) -> Links {
        match self.filter_node() {
            Some(node) => project_picker::toggle(&self.store.tree, &Links::default(), &node),
            None => Links::default(),
        }
    }

    /// Shows the tasks of a group, and of all it holds.
    pub fn set_group(&mut self, group: GroupId, window: &mut Window, cx: &mut Context<Self>) {
        if self.within.is_some() {
            return;
        }
        self.project = None;
        self.group = Some(group);
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// Opens the project switcher menu and reads what it offers to add.
    pub fn open_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_menu = true;
        link_picker::start_search(self, window, cx);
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
        // The window of a project keeps to it.
        if self.within.is_some() {
            return;
        }
        if project != self.project
            && settings::hold(self, settings::Pending::Project(project.clone()), cx)
        {
            self.project_menu = false;
            return;
        }
        self.project = project;
        self.group = None;
        self.project_menu = false;
        self.enter_route(window, cx);
        cx.notify();
    }

    /// The project filter, with its menu under it when open. `right`: the menu keeps to the
    /// right edge of the button.
    pub fn project_filter(&mut self, right: bool, cx: &mut Context<Self>) -> Div {
        let (label, sign): (SharedString, _) = match self.filter_node() {
            Some(Node::Group(id)) => {
                let name = self.store.tree.name(&id).unwrap_or_default();
                (name.to_owned().into(), AppIcon::Folder)
            }
            Some(Node::Project(id)) => (self.store.project_name(&id).into(), AppIcon::Filter),
            _ => (tr("ui.header.all_projects"), AppIcon::Filter),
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
            .child(icon(sign, ICON_SMALL))
            // In a wide place the arrow stays at the end.
            .child(div().flex_auto().min_w_0().truncate().child(label.clone()))
            .child(icon(AppIcon::ChevronDown, ICON_SMALL));
        div()
            .relative()
            .flex_none()
            .child(with_tooltip(focusable(button), label))
            .children(self.project_menu_under(right, cx))
    }

    fn project_menu_under(
        &mut self,
        right: bool,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.project_menu.then(|| {
            let place = div().absolute().top(px(46.));
            let place = if right {
                place.right_0()
            } else {
                place.left_0()
            };
            deferred(appear(
                "project-menu-appears",
                MENU,
                place.child(self.project_menu_view(cx)),
            ))
        })
    }

    /// The same as an icon, where there is no room for a name: blue when it hides tasks.
    /// [`Self::project_chosen`] says which project it is.
    pub fn project_filter_icon(&mut self, cx: &mut Context<Self>) -> Div {
        let chosen = self.filter_name();
        let label = chosen
            .clone()
            .map_or(tr("ui.header.all_projects"), Into::into);
        let open = self.project_menu;
        let button = square_button(
            "project-switcher",
            AppIcon::Filter,
            vec![label],
            SquareKind::Ghost,
        )
        .aria_expanded(open)
        .on_click(cx.listener(|this, _, window, cx| {
            if this.project_menu {
                this.project_menu = false;
                cx.notify();
            } else {
                this.open_project_menu(window, cx);
            }
        }));
        let button = match chosen {
            Some(_) => button
                .bg(c(theme::RUNNING_BG))
                .text_color(c(theme::RUNNING_TEXT)),
            None => button,
        };
        div()
            .relative()
            .flex_none()
            .child(button)
            .children(self.project_menu_under(false, cx))
    }

    /// The project or the group that hides the others, with a cross that takes it off.
    pub fn project_chosen(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.within.is_some() {
            return None;
        }
        let name = self.filter_name()?;
        let clear = icon_button(
            "project-clear",
            AppIcon::Close,
            tr("ui.header.all_projects"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| this.set_project(None, window, cx)));
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_3()
                .pr_1()
                .rounded(theme::radius_small())
                .bg(c(theme::RUNNING_BG))
                .text_size(theme::text_secondary())
                .text_color(c(theme::RUNNING_TEXT))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(clear),
        )
    }

    fn project_menu_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        // A page of the Configuration and the chats are about one project: there the groups are only titles.
        let in_config = NavTarget::of(&self.route).has_own_project();
        let query = self.picker_search.read(cx).value();
        let searching = !query.trim().is_empty();
        let store = &self.store;
        let chosen = self.filter_links();
        let mut rows = div();
        if !searching {
            let name = tr("ui.header.all_projects");
            let all = tree_row("pm-all".into(), 0, AppIcon::NavProjects, name, "", true);
            let all = if chosen.is_empty() { picked(all) } else { all };
            let all =
                all.on_click(cx.listener(|this, _, window, cx| this.set_project(None, window, cx)));
            rows = rows.child(foldable(&self.store.tree, None, all, cx));
        }
        let lines = project_picker::lines(
            &store.tree,
            &store.projects,
            &chosen,
            &query,
            Unfolded::Only(&self.picker_unfolded),
        );
        let nothing = lines.is_empty() && searching;
        for line in lines {
            let hint = match &line.node {
                Node::Project(id) => {
                    let project = store.projects.iter().find(|p| &p.id == id);
                    trn(
                        "ui.header.active_tasks",
                        project.map_or(0, |p| p.active_tasks),
                    )
                }
                _ => size_hint(&line),
            };
            let id = match &line.node {
                Node::Project(id) => format!("pm-{id}"),
                node => format!("pm-{}", node.key()),
            };
            let active = !in_config || !matches!(line.node, Node::Group(_));
            let on = line.pick == Pick::Yes;
            let name = line.name.clone();
            let row = tree_row(id, 0, mark(&line.node), name, hint, active);
            let row = if on { picked(row) } else { row };
            let row = match line.node.clone() {
                Node::Group(id) if active => {
                    row.on_click(cx.listener(move |this, _, window, cx| {
                        this.set_group(id.clone(), window, cx)
                    }))
                }
                Node::Project(id) => row.on_click(cx.listener(move |this, _, window, cx| {
                    this.set_project(Some(id.clone()), window, cx)
                })),
                _ => row,
            };
            rows = rows.child(foldable(&self.store.tree, Some(&line), row, cx));
        }
        if nothing {
            rows = rows.child(menu_title(tr("ui.pick.none_found")));
        }
        let addable: Vec<ProjectId> = self
            .addable_projects
            .iter()
            .filter(|p| p.as_str().contains(query.trim()))
            .cloned()
            .collect();
        if !addable.is_empty() {
            rows = rows.child(menu_title(tr("ui.header.add_project")));
        }
        for project in addable {
            let id = format!("pa-{project}");
            let name = project.to_string();
            rows = rows.child(tree_row(id, 0, AppIcon::Plus, name, "", true).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.add_project(project.clone(), window, cx)
                }),
            ));
        }
        let new = tree_row(
            "pm-new".into(),
            0,
            AppIcon::Plus,
            tr("ui.project.menu_new"),
            "",
            true,
        );
        tree_menu(self, "project-menu", rows)
            .child(div().h(px(1.)).bg(c(theme::BORDER)))
            .child(new.on_click(cx.listener(|this, _, window, cx| {
                this.project_menu = false;
                settings::open_create(this, window, cx)
            })))
    }
}
