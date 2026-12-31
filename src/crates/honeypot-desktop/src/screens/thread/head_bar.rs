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
use crate::task_windows;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::agent_review::ReviewPane;
use honeypot_view::board::{
    HeadTone, Row, TaskHead, head_tone, is_held_by_you, linked_text, task_head,
};
use honeypot_view::tabs::Tab;
use honeypot_view::team;
use honeypot_view::viewmodel;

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
/// Under this width, a tooltip says what is beside the status.
const WITH_BESIDE: f32 = 1400.;
/// Under this width, "Ask for a review" is an icon.
const WITH_REVIEW: f32 = 1000.;
/// Under this width, the squares alone say where the task stands.
const WITH_WORDS: f32 = 800.;
/// Under this width, the squares leave their room to the buttons: the page says where it stands.
const WITH_SQUARES: f32 = 720.;
/// Under this width, the icon of the project leaves its room to the name.
const WITH_SIGN: f32 = 900.;
/// What the buttons of a finished task take more than those of a run: start again, close, delete.
const OVER_MORE: f32 = 180.;
/// The same for a task that only waits for the human: delete, beside the button with words that
/// opens the review.
const DELETE: f32 = 92.;
/// The button of the own window, with the gap before it.
const OWN_WINDOW: f32 = 44.;
/// The spinner that says that some buttons are still to come: as wide as one of them.
const LOADING: f32 = 36.;
/// The least room of the project beside the name.
const PROJECT_MIN: f32 = 48.;

/// `room`: the width of the head.
pub(super) fn head_bar(shell: &Shell, row: &Row, room: f32, cx: &mut Context<Shell>) -> Div {
    // The rest of the head shares what this button leaves.
    let own_window = own_window(shell, row, cx);
    let room = room - own_window.as_ref().map_or(0., |_| OWN_WINDOW);
    let over = close_task::can_close(row.task.status);
    let waits = row.task.status.is_some_and(viewmodel::waits_for_human);
    let room = room
        - match (over, waits) {
            (true, _) => OVER_MORE,
            // It can be deleted from here too.
            (_, true) => DELETE,
            _ => 0.,
        };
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
    } else {
        bar = bar.child(div().flex_1());
    }
    // As close to the other buttons as they are to each other.
    bar.children(own_window.map(|button| button.ml(px(-10.))))
}

/// Opens the task in its own window, or brings that window back. Not in that window.
fn own_window(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    if shell.only.is_some() {
        return None;
    }
    let task = row.task.id.clone();
    let label = tr("ui.task_window.open");
    let button = lifecycle::square("own-window", AppIcon::OwnWindow, label);
    Some(button.on_click(
        cx.listener(move |this, _, window, cx| task_windows::show(this, &task, window, cx)),
    ))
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
    // What finds no room is cut at its edge, and never drawn over the status. The padding keeps
    // the focus ring of the pencil whole.
    let line = div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w(px(least))
        .h_full()
        .pr(px(4.))
        .overflow_hidden();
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
                .max_w(px(200.))
                .truncate()
                .text_size(theme::text_secondary())
                .text_color(c(muted))
                .child(project);
            let label = project_sheet::project_label(shell, &row.task, "thread", words, cx);
            // It gives way with the name; the pencil stays.
            div()
                .flex()
                .min_w(px(PROJECT_MIN))
                .overflow_hidden()
                .child(label)
        });
    // Without the room for its name, its icon opens the same sheet. The buttons come before it.
    let sign = (WITH_SIGN..WITH_PROJECT)
        .contains(&room)
        .then(|| project_sheet::project_icon(shell, &row.task, cx));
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
    let mut whole: Vec<String> = std::iter::once(head.title.clone())
        .chain(head.beside.clone())
        .chain(head.added.clone())
        .collect();
    if let Some(measure) = &head.measure {
        whole.push(measure.words.clone());
        whole.extend(measure.others.iter().cloned());
    }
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
    // As much of each as is kept: the status before what is beside it.
    let least_of = |text: &Option<String>, most: usize| match text {
        Some(text) if room >= WITH_BESIDE => text.chars().count().min(most) as f32 * LETTER + 8.,
        _ => 0.,
    };
    let title_least = head.title.chars().count().min(24) as f32 * LETTER;
    let (beside_least, added_least) = (least_of(&head.beside, 14), least_of(&head.added, 24));
    let words = div()
        .id("task-standing")
        .flex()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_2()
        .child(
            div()
                .when(head.title.chars().count() <= 24, |s| s.flex_none())
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::BOLD)
                .child(head.title.clone()),
        )
        .children(alert)
        .children(beside)
        .children(added);
    let words = (room >= WITH_WORDS).then(|| with_tooltip(words, whole.join(", ").into()));
    // The name gives way before the status and the squares do.
    let least = match &words {
        Some(_) => [
            title_least,
            if head.alert { ICON + 8. } else { 0. },
            beside_least,
            added_least,
        ]
        .iter()
        .sum(),
        None => 0.,
    };
    let measure = head.measure.as_ref().filter(|_| room >= WITH_SQUARES);
    let of_squares = measure.map_or(0., step_squares::width);
    let squares = measure.map(|measure| step_squares(row, measure, tone, faded));
    div()
        .flex()
        .flex_1()
        .min_w(px(match least + of_squares {
            0. => 0.,
            wide => wide + 28.,
        }))
        .overflow_hidden()
        .items_center()
        .justify_end()
        .gap(px(14.))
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
    let card = shell.store.task(&row.task.id);
    let run = shell.cockpit.shown_run(&row.task);
    if let (Some(card), Some(exec)) = (card, &run) {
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
    // Nothing comes from a machine that does not answer.
    let silent = shell.store.silent_place(&row.task.id).is_some();
    let missing = card.is_none() || run.is_none();
    if !silent && (missing || agent_review::is_loading(shell, &row.task.id)) {
        bar = bar.child(with_tooltip(
            div()
                .id("actions-loading")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(LOADING))
                .child(spinner("actions-spinner")),
            tr("ui.thread.actions_loading"),
        ));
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
