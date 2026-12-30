//! The head of the open task, over its tabs and its column: its name at left; where it stands, its
//! steps and what the human can do on the run at right. Yellow when the task waits for the human,
//! blue when it goes on without them.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::open_tab;
use super::step_squares::{self, step_squares};
use super::team_page::{self, Fills};
use crate::app::{Route, Shell};
use crate::screens::lifecycle::{self, BarLook};
use crate::screens::{
    agent_review, close_task, cut_notice, delete_task, machine_notice, prepare, project_sheet,
    task_filter,
};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::agent_review::ReviewPane;
use honeypot_view::board::{
    HeadTone, Row, TaskHead, head_tone, is_held_by_you, linked_text, task_head,
};
use honeypot_view::tabs::Tab;
use honeypot_view::team;

const HEIGHT: f32 = 60.;
/// The least the name of the task keeps.
const NAME_MIN: f32 = 140.;
/// The same, when the head has no room for words: the buttons stay whole.
const NAME_MIN_NARROW: f32 = 108.;
/// The field that changes it.
const NAME_FIELD: f32 = 420.;
/// About the width of a letter of the words, to keep them whole.
const LETTER: f32 = 8.;
/// Under this width, the project is not shown.
const WITH_PROJECT: f32 = 1150.;
/// Under this width, a tooltip says what is beside the count.
const WITH_BESIDE: f32 = 1250.;
/// Under this width, "Ask for a review" is an icon.
const WITH_REVIEW: f32 = 1000.;
/// Under this width, the squares alone say where the task stands.
const WITH_WORDS: f32 = 800.;
/// Under this width, the other plans are not shown.
const WITH_OTHERS: f32 = 1250.;

/// `room`: the width of the head.
pub(super) fn head_bar(shell: &Shell, row: &Row, room: f32, cx: &mut Context<Shell>) -> Div {
    let started = row.task.latest_execution.is_some();
    let closed = row.task.closed_at.is_some();
    let fills = team_page::fills(shell, row);
    let cut = shell.store.cut_for(&row.task.id).is_some();
    let tone = tone(shell, row);
    let (back, text, muted) = match tone {
        HeadTone::Yours => (theme::HONEY, theme::ON_ACCENT, theme::ON_ACCENT_MUTED),
        HeadTone::Going => (theme::GOING, theme::ON_GOING, theme::ON_GOING_MUTED),
        HeadTone::Quiet => (theme::SURFACE, theme::TEXT, theme::TEXT_SUBTLE),
    };
    let mut bar = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(18.))
        .w_full()
        .h(px(HEIGHT))
        .px_4()
        .bg(c(back))
        .text_color(c(text))
        .when(tone == HeadTone::Quiet, |s| {
            s.border_b_1().border_color(c(theme::BORDER))
        })
        .child(name(shell, row, room, muted, cx));
    // Never started, its page says what is missing.
    if started || closed {
        let head = told(shell, row);
        bar = bar.child(standing(row, &head, room, tone, muted, cut));
        bar = bar.children(actions(shell, row, fills, room, cx).map(|bar| bar.flex_none()));
    }
    bar
}

/// The colour of the open task, in its head and in the list.
pub(super) fn tone(shell: &Shell, row: &Row) -> HeadTone {
    let id = &row.task.id;
    // Nobody knows whether it still waits, or still goes on.
    match shell.store.cut_for(id).is_some() || shell.store.silent_place(id).is_some() {
        true => HeadTone::Quiet,
        false => head_tone(row),
    }
}

fn told(shell: &Shell, row: &Row) -> TaskHead {
    let mut head = task_head(row, &task_filter::scene(shell));
    if let Some(told) = team_page::head(shell, row) {
        head.title = told.title;
        head.beside = told.beside;
        (head.measure, head.added) = (None, None);
    }
    head
}

/// The name of the task, which the pencil changes in place, then its project and its machine.
fn name(shell: &Shell, row: &Row, room: f32, muted: Color, cx: &mut Context<Shell>) -> Div {
    let narrow = room < WITH_WORDS;
    let least = if narrow { NAME_MIN_NARROW } else { NAME_MIN };
    let line = div().flex().items_center().gap(px(10.)).min_w(px(least));
    if let Some(input) = prepare::name_input(shell, &row.task, cx) {
        return line
            .w(px(NAME_FIELD))
            .child(input.text_color(c(theme::TEXT)));
    }
    let title: SharedString = prepare::name(shell, &row.task, cx).into();
    let shown = div()
        .id("task-name")
        .min_w_0()
        .truncate()
        .font_family(theme::display())
        .text_size(theme::text_headline())
        .font_weight(FontWeight::BOLD)
        .child(title.clone());
    let project = Some(linked_text(&row.task))
        .filter(|project| !project.is_empty() && room >= WITH_PROJECT)
        .map(|project| {
            let words = div()
                .flex_none()
                .max_w(px(200.))
                .truncate()
                .text_size(theme::text_secondary())
                .text_color(c(muted))
                .child(project);
            project_sheet::project_label(shell, &row.task, "thread", words, cx)
        });
    // Without the room for its name, its icon opens the same sheet. The buttons come before it.
    let sign =
        (room < WITH_PROJECT && !narrow).then(|| project_sheet::project_icon(shell, &row.task, cx));
    let line = line
        .child(with_tooltip(shown, title))
        .children(project)
        .children(sign.flatten())
        .children(machine_notice::badge(&shell.store, &row.task.id));
    // Never started, its own page has the name.
    if row.task.latest_execution.is_none() {
        return line;
    }
    let task = row.task.clone();
    line.child(
        square_button(
            "rename-task",
            AppIcon::Edit,
            vec![tr("ui.thread.rename")],
            SquareKind::Head,
        )
        .size(px(32.))
        .bg(gpui_kit::transparent_black())
        .on_click(
            cx.listener(move |this, _, window, cx| prepare::start_naming(this, &task, window, cx)),
        ),
    )
}

/// Where the task stands, in words then in squares, against the buttons.
fn standing(
    row: &Row,
    head: &TaskHead,
    room: f32,
    tone: HeadTone,
    muted: Color,
    faded: bool,
) -> Div {
    let whole: Vec<String> = std::iter::once(head.title.clone())
        .chain(head.beside.clone())
        .chain(head.added.clone())
        .collect();
    let others = head.measure.as_ref().map(|measure| &measure.others);
    let others = others.filter(|others| !others.is_empty() && room >= WITH_OTHERS);
    let others = others.map(|others| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_end()
            .text_size(theme::text_meta())
            .text_color(c(muted))
            .children(others.iter().take(2).cloned())
    });
    // On a colour, red words would not be read: the sign says it.
    let alert = head.alert.then(|| match tone {
        HeadTone::Quiet => icon_colored(AppIcon::Failure, ICON, theme::DANGER),
        _ => icon(AppIcon::Failure, ICON),
    });
    let beside = head.beside.clone().filter(|_| room >= WITH_BESIDE);
    let beside = beside.map(|text| {
        div()
            .min_w_0()
            .truncate()
            .when(head.alert && tone == HeadTone::Quiet, |s| {
                s.text_color(c(theme::DANGER))
            })
            .child(text)
    });
    let added = head.added.clone().filter(|_| room >= WITH_BESIDE);
    let added = added.map(|text| div().flex_none().text_color(c(muted)).child(text));
    let words = div()
        .id("task-standing")
        .flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::BOLD)
                .child(head.title.clone()),
        )
        .children(alert)
        .children(beside)
        .children(added);
    let words = (room >= WITH_WORDS).then(|| with_tooltip(words, whole.join(", ").into()));
    // The name gives way before the count and the squares do.
    let least = match &words {
        Some(_) => head.title.chars().count() as f32 * LETTER,
        None => 0.,
    };
    let of_squares = (head.measure.as_ref()).map_or(0., step_squares::width);
    let squares = (head.measure.as_ref()).map(|measure| step_squares(row, measure, tone, faded));
    div()
        .flex()
        .flex_1()
        .min_w(px(least + of_squares + 28.))
        .items_center()
        .justify_end()
        .gap(px(14.))
        .children(others)
        .children(words)
        .children(squares)
}

/// The dark button is not here: something on the page asks first.
fn asks_elsewhere(shell: &Shell, row: &Row) -> bool {
    let pane = agent_review::pane(shell, &row.task)
        .filter(|_| !agent_review::shows_talk(shell, &row.task.id));
    match pane {
        // Nothing to press meanwhile.
        Some(ReviewPane::Running(_)) => true,
        Some(ReviewPane::Opinion(opinion)) => opinion.leads(),
        // The page has no card for the work to review: its button is here.
        Some(ReviewPane::Failed) => false,
        None => is_held_by_you(row),
    }
}

/// What the human can do on the run, then "the technical details".
fn actions(
    shell: &Shell,
    row: &Row,
    fills: Option<Fills>,
    room: f32,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let mut bar = div().flex().flex_none().items_center().gap_2();
    if row.task.latest_execution.is_some() {
        let shown = shell.thread.summary_docked
            || (shell.thread.summary_compact
                && shell.thread.tabs().visible().any(|tab| *tab == Tab::Home));
        let label = if shown {
            "ui.thread.hide_summary"
        } else {
            "ui.thread.show_summary"
        };
        bar = bar.child(
            lifecycle::square("toggle-summary", AppIcon::FileRead, tr(label))
                .aria_expanded(shown)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread.prefer_talk = shown;
                    this.thread.summary_choice = if this.thread.can_dock {
                        Some(!shown)
                    } else {
                        None
                    };
                    if !shown && !this.thread.can_dock {
                        super::open_tab(this, Tab::Home, cx);
                    }
                    cx.notify();
                })),
        );
    }
    if row.task.closed_at.is_some() {
        bar = bar.children(agent_review::head_buttons(
            shell,
            &row.task,
            room < WITH_REVIEW,
            cx,
        ));
        let (project, task) = (close_task::project_of(&row.task), row.task.id.clone());
        return Some(
            bar.child(
                lifecycle::square("reopen-task", AppIcon::Reopen, tr("ui.icons.reopen")).on_click(
                    cx.listener(move |this, _, window, cx| {
                        close_task::reopen(this, project.clone(), task.clone(), window, cx);
                    }),
                ),
            )
            .child(delete_task::delete_square(
                &row.task.id,
                &row.task.title,
                cx,
            )),
        );
    }
    let card = shell.store.task(&row.task.id)?;
    if let Some(exec) = &shell.cockpit.exec {
        bar = bar.children(agent_review::head_buttons(
            shell,
            &row.task,
            room < WITH_REVIEW,
            cx,
        ));
        let look = BarLook::Head {
            leads: team::what_leads(
                asks_elsewhere(shell, row),
                team::is_offered_beside(&row.task, shell.thread.team().proposal.as_ref()),
            ),
        };
        let cut = shell.store.cut_for(&row.task.id).is_some();
        let steer = match fills {
            Some(Fills::Offer) => open_plan(shell, cx),
            Some(Fills::Team) => (shell.thread.team().view.as_ref())
                .and_then(|team| lifecycle::team_bar(shell, card, team, exec, cx)),
            None => None,
        };
        let steer = steer.unwrap_or_else(|| lifecycle::action_bar(shell, card, exec, look, cx));
        bar = bar.child(cut_notice::still("steer-cut", steer, cut));
    }
    Some(
        bar.child(
            lifecycle::square(
                "open-details",
                AppIcon::PanelDetails,
                tr("ui.thread.details"),
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Cockpit, window, cx))),
        ),
    )
}

/// The plan a team is offered for, next to the offer.
fn open_plan(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let plan = Tab::Document(shell.thread.team().proposal.as_ref()?.document.clone());
    let open = lifecycle::square("open-plan", AppIcon::FileRead, tr("ui.team.head.open_plan"))
        .on_click(cx.listener(move |this, _, _, cx| open_tab(this, plan.clone(), cx)));
    Some(div().flex().child(open))
}
