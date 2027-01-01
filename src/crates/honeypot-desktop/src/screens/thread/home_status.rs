//! "Where it stands", on the first page of a task: the words and the facts, who works, the steps,
//! the documents, the points and the notes. In the column beside the conversation; in
//! one column, in the band over it (`standing_band`).

use gpui_kit::*;
use honeypot_core::PlanStatus;

use super::agent_list::state_icon;
use super::documents::notes;
use super::home_state::{Part, Told};
use super::page_parts::step_rows;
use super::side_rows::{self, Said};
use super::{drawers, home_documents, home_points, logbook, open_tab, report_card, show_review};
use crate::app::Shell;
use crate::screens::{cut_notice, machine_notice};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Row, at_work, is_held_by_you};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{AgentRow, AgentState, BatchFact, Standing, StandingText, steps_count};

/// Over this many steps to do, they take one line.
const SHORT: usize = 3;

/// The title of a column of the page.
pub(super) fn column_title(text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(px(28.))
        .font_family(theme::display())
        .text_size(theme::text_heading())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

/// The place of each part in the column. It never moves: what is missing leaves an empty one, so
/// that a click elsewhere can bring a part on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Standing,
    Work,
    Steps,
    Documents,
    Points,
    Notes,
    AgentNotes,
}

impl Place {
    /// Under all of them, when the request has no column of its own.
    pub(super) const REQUEST: usize = 7;

    const ALL: [Self; Self::REQUEST] = [
        Self::Standing,
        Self::Work,
        Self::Steps,
        Self::Documents,
        Self::Points,
        Self::Notes,
        Self::AgentNotes,
    ];
}

/// All the parts of the column, in order.
pub(super) fn parts(
    shell: &Shell,
    row: &Row,
    told: &Told,
    cx: &mut Context<Shell>,
) -> [Option<Div>; Place::REQUEST] {
    Place::ALL.map(|place| part(shell, row, told, place, cx))
}

pub(super) fn part(
    shell: &Shell,
    row: &Row,
    told: &Told,
    place: Place,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    match place {
        Place::Standing => Some(first(shell, row, told, cx)),
        Place::Work if told.request.is_some() => None,
        Place::Work => working(shell, row, cx),
        Place::Steps
            if told.request.is_some()
                && row
                    .task
                    .glance
                    .plans
                    .iter()
                    .any(|plan| plan.kind == honeypot_core::projection::PlanKind::Agent) =>
        {
            None
        }
        Place::Steps => steps(shell, row, cx),
        Place::Documents => home_documents::section(shell, cx),
        Place::Points => home_points::section(shell, &row.task, cx),
        Place::Notes => home_documents::private_notes(shell, cx),
        Place::AgentNotes => notes(shell, cx),
    }
}

/// The last report and where the task stands. The report comes first, except while an agent works:
/// then what goes on now does.
fn first(shell: &Shell, row: &Row, told: &Told, cx: &mut Context<Shell>) -> Div {
    let report = report_card::card(shell, cx);
    let stands = match &told.request {
        Some(request) => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(super::request_card::card(shell, request, true, cx))
            .children(supplement(shell, told, cx)),
        None => standing(shell, told.standing.as_ref(), cx),
    };
    let column = div().flex().flex_col().gap(px(22.)).min_w_0();
    match at_work(&row.task) > 0 {
        true => column.child(stands).children(report),
        false => column.children(report).child(stands),
    }
}

pub(super) fn supplement(shell: &Shell, told: &Told, cx: &mut Context<Shell>) -> Option<Div> {
    let current = told.standing.as_ref()?;
    if current.title == tr("ui.thread.recap") {
        return Some(standing(shell, Some(current), cx));
    }
    (!current.facts.is_empty() || current.passed.is_some()).then(|| {
        let mut current = current.clone();
        if current.passed.is_none() {
            current.text = StandingText::Plain(String::new());
            current.author = None;
        }
        current.before = None;
        words(&current, cx)
    })
}

/// The title, when it was said, the words, then the facts.
fn standing(shell: &Shell, standing: Option<&Standing>, cx: &mut Context<Shell>) -> Div {
    let title = standing.map_or(tr("ui.thread.status"), |s| s.title.clone().into());
    let quoted = standing.is_some_and(|s| matches!(s.text, StandingText::Quote(_)));
    let when = standing
        // The line under the words of an agent says it.
        .filter(|_| !quoted)
        .and_then(|s| s.when.clone())
        .map(|when| {
            let meta = div()
                .id("standing-when")
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(when);
            match standing.and_then(|s| s.author.clone()) {
                Some(author) => with_tooltip(meta, author.into()),
                None => meta,
            }
        });
    let seen = machine_notice::seen_at(shell);
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_2()
        .child(column_title(title).flex_1())
        .children(seen)
        .children(when);
    let column = div().flex().flex_col().gap_2().min_w_0().child(head);
    match standing {
        Some(standing) => column.child(words(standing, cx)),
        None if !shell.thread.ready => column.children(super::waiting::loading(shell)),
        None => column,
    }
}

/// What the tests say, on green or on red.
fn result(words: Div, passed: bool) -> Div {
    let (sign, ink, back) = match passed {
        true => (AppIcon::CircleCheck, theme::SUCCESS, theme::SUCCESS_BG),
        false => (AppIcon::CircleX, theme::DANGER, theme::DANGER_BG),
    };
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_w_0()
        .px_3()
        .py(px(10.))
        .rounded(theme::radius())
        .bg(c(back))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(ink))
        .child(div().flex_none().child(icon_colored(sign, ICON, ink)))
        .child(words.min_w_0())
}

/// The words, who said them when it matters, and the facts.
pub(super) fn words(standing: &Standing, cx: &mut Context<Shell>) -> Div {
    let text = match &standing.text {
        StandingText::Plain(text) => Some(selectable("standing-text", text.clone())),
        StandingText::Quote(text) => {
            Some(selectable("standing-text", text.clone()).text_color(c(theme::TEXT)))
        }
        // The card of the report says it.
        StandingText::Document { .. } => None,
    };
    let quoted = matches!(standing.text, StandingText::Quote(_));
    let author = standing.author.clone().filter(|_| quoted).map(|author| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(author)
    });
    let before = standing.before.clone().map(|before| {
        div()
            .line_clamp(3)
            .text_ellipsis()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(before)
    });
    // The result of the tests has its own card; what else there is to open goes under it.
    let (tests, facts): (Vec<BatchFact>, Vec<BatchFact>) =
        (standing.facts.iter().cloned()).partition(|fact| fact.passed.is_some());
    let tests = tests
        .into_iter()
        .filter_map(|fact| Some(result(div().child(fact.text), fact.passed?)));
    let text = match standing.passed {
        Some(passed) => Some(result(div().children(text), passed)),
        None => text.map(|text| div().min_w_0().child(text)),
    };
    let facts = logbook::facts("standing", &facts, cx);
    div()
        .flex()
        .flex_col()
        .gap_2()
        .min_w_0()
        .children(text)
        .children(author)
        .children(tests)
        .children(
            (!facts.is_empty())
                .then(|| div().flex().flex_wrap().gap_x_4().gap_y_1().children(facts)),
        )
        .children(before)
}

/// Only the agents that work; the ones that wait are in the list of agents.
fn working(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let agents: Vec<AgentRow> = drawers::agent_groups(shell, row)
        .into_iter()
        .flat_map(|group| group.rows)
        .filter(|agent| agent.state == AgentState::Working)
        .collect();
    if agents.is_empty() {
        return None;
    }
    let still = cut_notice::open_cut(shell).is_some();
    let held = is_held_by_you(row);
    let lines: Vec<_> = agents
        .iter()
        .map(|agent| {
            let doing = agent.facts.doing.first();
            let note = doing.map_or(&agent.line, |doing| &doing.text);
            let said = Said {
                title: agent.title.clone().into(),
                note: Some(SharedString::from(note.clone())).filter(|note| !note.is_empty()),
                when: agent.age.clone().into(),
                ..Said::default()
            };
            let id = &agent.agent;
            let (tab, reviewer) = (Tab::Agent(agent.agent.clone()), agent.reviewer);
            side_rows::opening(
                SharedString::from(format!("status-{}-{}", id.execution, id.agent)),
                state_icon(agent, still, held),
                said,
                cx,
                move |shell, _, cx| match reviewer {
                    true => show_review(shell, cx),
                    false => open_tab(shell, tab.clone(), cx),
                },
            )
        })
        .collect();
    let heading = side_rows::heading(tr("ui.thread.status.working"), "", Vec::new());
    Some(side_rows::section(heading).children(lines))
}

/// The steps by name: the one in progress and what is left; the others are folded.
fn steps(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let progress = row.task.progress.as_ref()?;
    if progress.steps.is_empty() {
        return None;
    }
    let of = |status: PlanStatus| {
        let steps = progress.steps.iter().filter(move |s| s.status == status);
        steps.cloned().collect::<Vec<_>>()
    };
    let (done, now, left) = (
        of(PlanStatus::Completed),
        of(PlanStatus::InProgress),
        of(PlanStatus::Pending),
    );
    let open = &shell.thread.home().open;
    let rows = |steps: &[_]| step_rows(steps).py_1();
    let unfolds = |id: &'static str, rows| shell.veils.unfolding(id, theme::SURFACE_SOFT, rows);
    let short = left.len() > SHORT;
    let heading = side_rows::heading(tr("ui.home.steps"), steps_count(progress), Vec::new());
    let mut section = side_rows::section(heading)
        .children((!now.is_empty()).then(|| rows(&now)))
        .children((!short && !left.is_empty()).then(|| rows(&left)));
    if short {
        let title = trn("ui.home.steps.todo", left.len());
        section = section
            .child(side_rows::fold(shell, Part::StepsToDo, title, None, cx))
            .child(unfolds(
                "steps-to-do",
                open.contains(&Part::StepsToDo).then(|| rows(&left)),
            ));
    }
    if !done.is_empty() {
        let title = trn("ui.home.steps.fold", done.len());
        section = section
            .child(side_rows::fold(shell, Part::StepsDone, title, None, cx))
            .child(unfolds(
                "steps-done",
                open.contains(&Part::StepsDone).then(|| rows(&done)),
            ));
    }
    Some(section)
}
