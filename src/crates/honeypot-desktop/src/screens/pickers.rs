//! What the forms of a task share: who does the work (one agent, or a recipe) and the projects
//! of the task. The parts of a menu also serve the other forms. One menu is open at a time ([`Shell::open_menu`]); a click outside or Esc
//! closes it.

use gpui_kit::*;
use honeypot_config::{SINGLE_AGENT_PREFIX, single_agent};
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::screens::engine_fields::ModelPlace;
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::harness_title;

/// Where a picker stands: two pickers on screen never open together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    NewTask,
    Prepare,
    Launch,
    Description,
}

/// The menu that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// Who does the work.
    Launcher(Place),
    /// The projects to add.
    Projects(Place),
    /// What an agent may do alone, by the message box it stands in.
    Rights(EntityId),
    /// The model and the effort of an agent.
    Model(EntityId),
    /// How wide the conversations are, from the page of this agent.
    Width(u64),
    /// The models of a harness.
    Models(ModelPlace),
}

type PickLauncher = fn(&mut Shell, String, &mut Window, &mut Context<Shell>);
type SetProjects = fn(&mut Shell, Vec<ProjectId>, &mut Window, &mut Context<Shell>);

/// One line of the "who does the work" menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    /// What the service starts: `agent:<name>`, or the name of a recipe.
    pub id: String,
    pub name: String,
    pub hint: String,
}

/// The agents, then the recipes a task of `project` can use.
pub fn launchers(store: &Store, project: Option<&ProjectId>) -> (Vec<Launcher>, Vec<Launcher>) {
    let agents = store
        .client
        .agents(project)
        .unwrap_or_default()
        .into_iter()
        .map(|agent| Launcher {
            id: format!("{SINGLE_AGENT_PREFIX}{}", agent.name),
            hint: match &agent.model {
                Some(model) => format!("{} · {model}", harness_title(&agent.harness)),
                None => harness_title(&agent.harness),
            },
            name: agent.name,
        })
        .collect();
    let recipes = store
        .client
        .orchestrations_in(project)
        .unwrap_or_default()
        .into_iter()
        .filter(|recipe| recipe.valid)
        .map(|recipe| Launcher {
            hint: trn("ui.pick.steps", recipe.steps.len()).into(),
            name: recipe.id.clone(),
            id: recipe.id,
        })
        .collect();
    (agents, recipes)
}

/// What is chosen at first: `wanted` when it exists here, else the last one used, else the
/// first recipe, else the first agent.
pub fn default_launcher(
    (agents, recipes): &(Vec<Launcher>, Vec<Launcher>),
    wanted: Option<&str>,
    last: Option<&str>,
) -> Option<String> {
    let known = |id: &str| agents.iter().chain(recipes).any(|l| l.id == id);
    wanted
        .into_iter()
        .chain(last)
        .find(|id| known(id))
        .map(str::to_owned)
        .or_else(|| recipes.iter().chain(agents).next().map(|l| l.id.clone()))
}

/// The launcher of a form: the one picked when it exists for these projects, else the default.
pub fn chosen(store: &Store, projects: &[ProjectId], picked: Option<&str>) -> Option<String> {
    default_launcher(
        &launchers(store, projects.first()),
        picked,
        crate::prefs::last_recipe().as_deref(),
    )
}

/// Opens or closes a menu.
pub fn toggle(shell: &mut Shell, menu: Menu, cx: &mut Context<Shell>) {
    shell.open_menu = (shell.open_menu != Some(menu)).then_some(menu);
    cx.notify();
}

/// A menu under its button, kept inside the window. `right`: aligned on the right edge.
pub fn below(menu: Stateful<Div>, right: bool) -> Div {
    let (place, anchor) = if right {
        (div().right_0(), Anchor::TopRight)
    } else {
        (div().left_0(), Anchor::TopLeft)
    };
    place.absolute().top(px(TALL + 6.)).child(deferred(
        anchored()
            .anchor(anchor)
            .snap_to_window_with_margin(px(8.))
            .child(menu),
    ))
}

pub fn menu_box(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .w(px(300.))
        .max_h(px(380.))
        .overflow_y_scroll()
        .p_1()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_menu())
        .shadow_lg()
}

pub fn menu_title(text: SharedString) -> Div {
    div()
        .px_2()
        .pt_2()
        .pb_1()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text)
}

pub(super) fn menu_row(id: String, name: String, hint: String, selected: bool) -> Stateful<Div> {
    let row = div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_2()
        .py(px(7.))
        .rounded(theme::radius_small())
        .text_size(px(theme::TEXT_SECONDARY))
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(name.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children((!hint.is_empty()).then(|| {
            div()
                .flex_none()
                .max_w(px(130.))
                .truncate()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint)
        }));
    let row = focusable(row);
    if selected {
        row.bg(c(theme::SURFACE_MUTED))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        row
    }
}

/// The button that says who does the work, with its menu: the agents, then the recipes.
pub fn launcher_picker(
    shell: &Shell,
    place: Place,
    projects: &[ProjectId],
    selected: Option<&str>,
    pick: PickLauncher,
    cx: &mut Context<Shell>,
) -> Div {
    let menu = Menu::Launcher(place);
    let label: SharedString = match selected {
        Some(id) => honeypot_view::board::launcher_name(id).to_owned().into(),
        None => tr("ui.pick.nobody"),
    };
    let mark = match selected.map(single_agent) {
        Some(Some(_)) => AppIcon::Agent,
        _ => AppIcon::Workflow,
    };
    let button = div()
        .id(SharedString::from(format!("launcher-{place:?}")))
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
        .aria_label(label.clone())
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |this, _, _, cx| toggle(this, menu, cx)))
        .child(icon(mark, ICON_SMALL))
        .child(div().min_w_0().truncate().child(label))
        .child(icon(AppIcon::ChevronDown, ICON_SMALL));
    let list = (shell.open_menu == Some(menu)).then(|| {
        let (agents, recipes) = launchers(&shell.store, projects.first());
        let mut view = menu_box("launcher-menu");
        if agents.is_empty() && recipes.is_empty() {
            view = view.child(menu_title(tr("ui.pick.empty")));
        }
        for (title, list) in [("ui.pick.agents", agents), ("ui.pick.recipes", recipes)] {
            if list.is_empty() {
                continue;
            }
            view = view.child(menu_title(tr(title)));
            for line in list {
                let on = selected == Some(line.id.as_str());
                let id = line.id.clone();
                view = view.child(
                    menu_row(format!("pick-{id}"), line.name, line.hint, on).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.open_menu = None;
                            pick(this, id.clone(), window, cx);
                            cx.notify();
                        },
                    )),
                );
            }
        }
        below(view, true)
    });
    div()
        .relative()
        .flex_none()
        .child(with_tooltip(focusable(button), tr("ui.pick.tip")))
        .children(list)
}

/// The projects as chips, each with its remove button, then "+" with the list of the others.
pub fn project_chips(
    shell: &Shell,
    place: Place,
    selected: &[ProjectId],
    set: SetProjects,
    cx: &mut Context<Shell>,
) -> Div {
    let menu = Menu::Projects(place);
    let mut chips = div().flex().flex_wrap().items_center().gap_2();
    for project in selected {
        let rest: Vec<ProjectId> = selected.iter().filter(|p| *p != project).cloned().collect();
        chips = chips.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(34.))
                .pl(px(10.))
                .pr_1()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE))
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_SECONDARY))
                .child(shell.store.project_name(project))
                .child(
                    icon_button(
                        SharedString::from(format!("unlink-{place:?}-{project}")),
                        AppIcon::Close,
                        tr("ui.thread.projects.remove"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        set(this, rest.clone(), window, cx);
                        cx.notify();
                    })),
                ),
        );
    }
    let others: Vec<&ProjectSummary> = shell
        .store
        .projects
        .iter()
        .filter(|p| !selected.contains(&p.id))
        .collect();
    if others.is_empty() {
        return chips;
    }
    let add = square_button(
        SharedString::from(format!("link-{place:?}")),
        AppIcon::Plus,
        vec![tr("ui.thread.projects.add")],
        SquareKind::Outline,
    )
    .on_click(cx.listener(move |this, _, _, cx| toggle(this, menu, cx)));
    let list = (shell.open_menu == Some(menu)).then(|| {
        let mut view = menu_box("projects-menu");
        for project in others {
            let mut all = selected.to_vec();
            all.push(project.id.clone());
            view = view.child(
                menu_row(
                    format!("link-{}", project.id),
                    project.label(),
                    String::new(),
                    false,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_menu = None;
                    set(this, all.clone(), window, cx);
                    cx.notify();
                })),
            );
        }
        below(view, false)
    });
    // Without a project the button says what it is for.
    let empty = selected
        .is_empty()
        .then(|| muted(tr("ui.pick.no_project")).flex_none());
    chips
        .child(div().relative().flex_none().child(add).children(list))
        .children(empty)
}

#[cfg(test)]
mod tests {
    use super::{Launcher, default_launcher};

    fn launcher(id: &str) -> Launcher {
        Launcher {
            id: id.into(),
            name: honeypot_view::board::launcher_name(id).into(),
            hint: String::new(),
        }
    }

    #[test]
    fn the_first_choice_exists_in_the_project() {
        let lists = (
            vec![launcher("agent:opus")],
            vec![launcher("feature"), launcher("fix")],
        );
        let pick = |wanted, last| default_launcher(&lists, wanted, last);
        assert_eq!(pick(Some("fix"), Some("agent:opus")).unwrap(), "fix");
        assert_eq!(
            pick(Some("gone"), Some("agent:opus")).unwrap(),
            "agent:opus"
        );
        assert_eq!(pick(None, Some("gone")).unwrap(), "feature");
        let agents_only = (lists.0.clone(), vec![]);
        assert_eq!(
            default_launcher(&agents_only, None, None).unwrap(),
            "agent:opus"
        );
        assert_eq!(default_launcher(&(vec![], vec![]), Some("x"), None), None);
        assert_eq!(honeypot_view::board::launcher_name("agent:opus"), "opus");
        assert_eq!(honeypot_view::board::launcher_name("feature"), "feature");
    }
}
