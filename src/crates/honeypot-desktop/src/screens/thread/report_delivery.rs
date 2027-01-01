//! Under the report: where the code stands now, and the two ways it leaves. Merge, or make a pull
//! request, without asking an agent for it (`honeypot-view/src/delivery.rs` says what is offered).

use gpui_kit::*;

use super::git_actions;
use super::git_drawer::{conflict_panel, form_view};
use crate::app::Shell;
use crate::screens::app_update::open_page;
use crate::screens::cut_notice;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::branches;
use honeypot_view::delivery::{self, Fact, Way, WorkLine};

fn fact_view(fact: &Fact) -> Div {
    let (sign, color) = match fact.settled {
        true => (AppIcon::Check, theme::SUCCESS_TEXT),
        false => (AppIcon::Clock, theme::TEXT_SUBTLE),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(icon_colored(sign, ICON_SMALL, color))
        .child(fact.text.clone())
}

fn way_button(
    shell: &Shell,
    line: &WorkLine,
    way: Way,
    kind: BtnKind,
    beside_report: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = format!("leave-{beside_report}-{way:?}-{}", line.place);
    let button = low(button(SharedString::from(id), line.label(way), kind)).flex_none();
    if cut_notice::open_is_quiet(shell) {
        return disabled(button);
    }
    let place = line.place.clone();
    button.on_click(cx.listener(move |this, _, window, cx| {
        git_actions::ask_to_leave(this, &place, way, beside_report, window, cx);
    }))
}

/// "Make a PR", or what can be done with the one that is open.
pub(super) fn pull_request_buttons(
    shell: &Shell,
    line: &WorkLine,
    beside_report: bool,
    cx: &mut Context<Shell>,
) -> Vec<Stateful<Div>> {
    let mut buttons = Vec::new();
    if line.propose {
        let kind = BtnKind::Secondary;
        let make = way_button(shell, line, Way::PullRequest, kind, beside_report, cx);
        buttons.push(make);
    }
    if let Some(url) = line.pull_request.clone() {
        let id = SharedString::from(format!("open-pr-{beside_report}-{}", line.place));
        let open = low(button(id, tr("ui.delivery.pr.open"), BtnKind::Secondary)).flex_none();
        buttons.push(open.on_click(cx.listener(move |this, _, _, cx| {
            open_page(this, &url, cx);
        })));
    }
    buttons
}

/// The code of one branch: what is true of it, then what is being asked or can be.
fn line_view(
    shell: &Shell,
    line: &WorkLine,
    named: bool,
    read: Option<Stateful<Div>>,
    calls: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let work = shell.thread.git();
    let form = work.form.as_ref();
    let form = form.filter(|form| form.place == line.place && form.beside_report());
    let asked = form.and_then(|form| {
        let question = form.leaving.as_ref()?.question.clone();
        let view = form_view(Some(question.title), question.why, question.go, form, cx);
        // In a wide page, its two buttons stay side by side.
        Some(view.max_w(px(560.)))
    });
    let repos = branches::repos(&shell.thread.places);
    let mut open = repos.iter().flat_map(|repo| &repo.open);
    let branch = open.find(|branch| branch.place.id == line.place);
    let conflict = branch.and_then(|branch| Some((branch, work.conflict(branch)?)));
    let mut buttons: Vec<_> = read.into_iter().collect();
    if asked.is_none() {
        // A conflict is solved first: the panel says it, and has the button to notice.
        if line.merge && conflict.is_none() {
            let kind = match calls {
                true => BtnKind::Primary,
                false => BtnKind::Secondary,
            };
            buttons.push(way_button(shell, line, Way::Merge, kind, true, cx));
        }
        buttons.extend(pull_request_buttons(shell, line, true, cx));
    }
    let name = named.then(|| {
        div()
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::MEDIUM)
            .truncate()
            .child(line.name.clone())
    });
    let facts = line.facts.iter().map(fact_view);
    let panel = conflict.map(|(branch, conflict)| {
        conflict_panel(shell, branch, &conflict, cx).rounded(theme::radius())
    });
    div()
        .flex()
        .flex_col()
        .gap_2()
        .min_w_0()
        .children(name)
        .child(div().flex().flex_wrap().gap_x_4().gap_y_1().children(facts))
        .children(panel)
        .children(asked)
        .children(
            (!buttons.is_empty())
                .then(|| div().flex().flex_wrap().gap_2().pt_1().children(buttons)),
        )
}

fn lines(shell: &Shell) -> Vec<WorkLine> {
    let task = shell.thread.task.as_ref();
    let row = task.and_then(|task| shell.store.board_task(task));
    let merged_in = row.and_then(|row| row.glance.landed.as_deref());
    delivery::work_lines(&shell.thread.places, merged_in)
}

/// `read`: the button of the report, first. `unread`: that one calls, the others wait.
pub(super) fn view(
    shell: &Shell,
    read: Stateful<Div>,
    unread: bool,
    cx: &mut Context<Shell>,
) -> Div {
    match lines(shell).as_slice() {
        [] => div().flex().pt_1().child(read),
        [line] => under_a_rule().child(line_view(shell, line, false, Some(read), !unread, cx)),
        lines => div()
            .flex()
            .flex_col()
            .gap_3()
            .min_w_0()
            .child(div().flex().pt_1().child(read))
            .child(all(shell, lines, cx)),
    }
}

/// Where no button of the report stands. `None`: no code, or an agent is at it.
pub(super) fn alone(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let lines = lines(shell);
    // One dark button at a time: the header has the one of a report not read yet.
    let calls = super::report_card::shown(shell).is_none_or(|report| !report.unread);
    match lines.as_slice() {
        [] => None,
        [line] if line.at_work => None,
        [line] => Some(under_a_rule().child(line_view(shell, line, false, None, calls, cx))),
        lines => Some(all(shell, lines, cx)),
    }
}

fn all(shell: &Shell, lines: &[WorkLine], cx: &mut Context<Shell>) -> Div {
    let lines: Vec<_> = (lines.iter())
        .map(|line| line_view(shell, line, true, None, false, cx))
        .collect();
    under_a_rule().children(lines)
}

fn under_a_rule() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .min_w_0()
        .pt_2()
        .border_t_1()
        .border_color(c(theme::BORDER))
}
