//! Who does the work of a task: one agent, or a recipe. The parts of a menu also serve the other
//! forms. One menu is open at a time ([`Shell::open_menu`]); a click outside or Esc
//! closes it.

use gpui_kit::*;
use honeypot_config::{SINGLE_AGENT_PREFIX, single_agent};
use honeypot_core::{ProjectId, TeamRole};

use crate::app::Shell;
use crate::screens::engine_fields::ModelPlace;
use crate::store::Side;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Group;
use honeypot_view::thread::harness_title;

/// Where a picker stands: two pickers on screen never open together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    NewTask,
    Prepare,
    Launch,
    Description,
    /// One more agent in the open task: agents only.
    NewAgent,
    /// A task that comes back, in the sheet of a project.
    Repeat,
}

/// The menu that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// Who does the work.
    Launcher(Place),
    /// The groups and the projects to link (`link_picker.rs`).
    Projects(Place),
    /// The group of a dropped folder (`add_folder.rs`).
    FolderGroup,
    /// What an agent may do alone, by the message box it stands in.
    Rights(EntityId),
    /// The model and the effort of an agent.
    Model(EntityId),
    /// The account an agent works under.
    Account(EntityId),
    /// The account the open chat works under.
    ChatAccount,
    /// How wide the conversations are, from the page of this agent.
    Width(u64),
    /// What else can be done with a point.
    Point(u64),
    /// How long a task is put aside, from its line or from its page.
    Snooze(u64),
    /// The other ways to hand over the ticked points.
    PointWays,
    /// The other gestures of a review, and those of its open request.
    ReviewMore,
    ReviewRequest,
    /// The versions of a document and what can be done with it, from its tab.
    Document(u64, DocumentMenu),
    /// Where to open a terminal, from the tabs of this pane.
    Terminal(usize),
    /// The models of a harness.
    Models(ModelPlace),
    LaunchSafety(ModelPlace),
    /// The model of the nth agent of a team not started yet.
    TeamModel(usize),
    /// What can be done on a line of the Projects view.
    Tree,
    /// The repositories to open a terminal in, from the sheet of a project.
    ProjectTerminal,
    /// What can be done on all the tasks of a group (`group_actions.rs`).
    Group(Group),
    /// The branch a run starts from on another machine, in the nth repository
    /// (`launch_checks/branch_menu.rs`).
    Branch(Place, usize),
    /// The machine of a new task (`new_task/place.rs`).
    Where,
    /// The machine whose tasks are shown (`machine_filter.rs`).
    Machines,
    /// The language of the text of a pull request (`pull_request.rs`).
    PullRequestLanguage,
    /// The choices of the first-launch guide.
    Guide(GuideMenu),
    /// The window that asks another agent for a review, and the list of its models
    /// (`agent_review/ask.rs`).
    AskReview {
        list: Option<AskList>,
    },
    /// The model of a role of the team (`roles.rs`).
    Role(TeamRole),
}

/// A list of the window that asks for a review: what the nth agent runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AskList {
    pub reader: usize,
    pub of: AskPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskPart {
    Harness,
    Model,
    Effort,
}

/// The menus of the page of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentMenu {
    Versions,
    Compare,
    More,
}

/// The lists of the first-launch guide that are not lists of models.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideMenu {
    /// What the main agent runs on.
    Main,
    /// What the concierge runs on.
    Concierge,
    /// The project of the first task.
    Project,
}

impl Place {
    /// What the machine of this form said: its projects, its agents.
    pub fn side(self, shell: &Shell) -> &Side {
        let task = match self {
            Self::NewTask => return shell.new_task.side(&shell.store),
            Self::Repeat => return &shell.store,
            Self::Prepare => shell.prepare.task.as_ref(),
            Self::Launch => shell.launch.as_ref().map(|dialog| &dialog.task),
            Self::Description => shell.cockpit.selected.as_ref(),
            Self::NewAgent => shell.thread.task.as_ref(),
        };
        task.map_or(&shell.store, |task| shell.store.at(task))
    }
}

type PickLauncher = fn(&mut Shell, String, &mut Window, &mut Context<Shell>);

/// One line of the "who does the work" menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    /// What the service starts: `agent:<name>`, or the name of a recipe.
    pub id: String,
    pub name: String,
    pub hint: String,
}

/// The agents, then the recipes a task of `project` can use.
pub fn launchers(store: &Side, project: Option<&ProjectId>) -> (Vec<Launcher>, Vec<Launcher>) {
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
pub fn chosen(store: &Side, projects: &[ProjectId], picked: Option<&str>) -> Option<String> {
    default_launcher(
        &launchers(store, projects.first()),
        picked,
        crate::prefs::last_recipe().as_deref(),
    )
}

/// Opens or closes a menu.
pub fn toggle(shell: &mut Shell, menu: Menu, cx: &mut Context<Shell>) {
    shell.open_menu = (shell.open_menu != Some(menu)).then_some(menu);
    shell.menu_at = None;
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

/// A field that opens the list of its choices. The caller adds the click and the list.
pub fn select(
    id: impl Into<ElementId>,
    label: SharedString,
    value: impl Into<SharedString>,
    open: bool,
) -> Stateful<Div> {
    let value = value.into();
    focusable(
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .px_3()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{label} : {value}"))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .child(div().flex_1().min_w_0().truncate().child(value))
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )),
    )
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
        .shadow(theme::shadow_floating())
}

pub fn menu_title(text: SharedString) -> Div {
    div()
        .px_2()
        .pt_2()
        .pb_1()
        .text_size(theme::text_meta())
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
        .text_size(theme::text_secondary())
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
                .text_size(theme::text_meta())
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

/// A line of a menu of actions: what it does, and what follows.
pub fn choice_row(
    id: SharedString,
    sign: AppIcon,
    label: String,
    hint: Option<String>,
) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .gap(px(10.))
            .px(px(10.))
            .py_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::MenuItem)
            .aria_label(label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(div().flex_none().pt(px(2.)).child(icon(sign, ICON)))
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(div().text_size(theme::text_secondary()).child(label))
            .children(hint.map(|hint| {
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(hint)
            })),
    )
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
        let (agents, mut recipes) = launchers(place.side(shell), projects.first());
        if place == Place::NewAgent {
            recipes.clear();
        }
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
