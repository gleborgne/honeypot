//! The requests of the human: one row each, the open one with its words, its proof and the
//! buttons that say what the human thinks of it.

use gpui_kit::*;

use super::column::{Edge, block, line, sign, unfold};
use super::judge::{self, GOOD_KEY, HOLD, REDO_KEY};
use super::screen::{Shown, small_words};
use super::select;
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::context_menu::{by_right_click, placed};
use crate::screens::cut_notice;
use crate::screens::pickers::{self, Menu};
use crate::screens::points::{self, field::Field};
use honeypot_core::review_guide::RequestState;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{PointGesture, RedoForm};
use honeypot_view::review::{
    CriterionRow, Folded, OpenRequest, Panel, RequestGesture, RequestList, RequestRow, Selected,
};

/// Where the title of a row begins: the words of the request are under it.
const INDENT: f32 = 16. + 8. + 22. + 8.;

pub(super) fn list(
    shell: &Shell,
    shown: &Shown,
    list: &RequestList,
    cx: &mut Context<Shell>,
) -> Div {
    let mut card = block();
    let end = list.rows.len();
    for (n, one) in list.rows.iter().enumerate() {
        let edge = Edge {
            first: n == 0,
            last: n + 1 == end && list.folded.is_none(),
        };
        card = card.child(row(shell, shown, one, edge, cx));
    }
    if let Some(folded) = &list.folded {
        let edge = Edge {
            first: list.rows.is_empty(),
            last: !folded.open || folded.rows.is_empty(),
        };
        card = card.child(fold(folded, edge, cx));
        let rows = folded.open.then(|| {
            let mut rows = div().flex().flex_col();
            let end = folded.rows.len();
            for (n, one) in folded.rows.iter().enumerate() {
                let edge = Edge {
                    first: false,
                    last: n + 1 == end,
                };
                rows = rows.child(row(shell, shown, one, edge, cx));
            }
            rows
        });
        card = card.child((shell.veils).unfolding("guided-unfolds", theme::SURFACE, rows));
    }
    card
}

fn fold(folded: &Folded, edge: Edge, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mark = match folded.open {
        true => AppIcon::ChevronDown,
        false => AppIcon::ChevronRight,
    };
    focusable(line("guided-unchanged".into(), edge, false))
        .min_h(px(38.))
        .px_4()
        .flex()
        .items_center()
        .gap(px(10.))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(folded.text.clone())
        .aria_expanded(folded.open)
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .child(icon_colored(mark, ICON, theme::TEXT))
        .child(div().flex_1().min_w_0().child(folded.text.clone()))
        .child(small_words(folded.numbers.clone()))
        .on_click(cx.listener(|shell, _, _, cx| unfold(shell, cx)))
}

fn row(
    shell: &Shell,
    shown: &Shown,
    row: &RequestRow,
    edge: Edge,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    // Under the three choices, the row they are about; under the corrections, none.
    let on = match (&shown.panel, &shown.open_points) {
        (Some(Panel::OpenPoints { .. }), Some(panel)) => panel.ids.contains(&row.point),
        (Some(Panel::Corrections), _) => false,
        _ => row.selected,
    };
    let open = shown.request.as_ref().filter(|request| {
        request.point == row.point && !matches!(shown.panel, Some(Panel::OpenPoints { .. }))
    });
    let point = row.point;
    let good = matches!(row.state, RequestState::Good | RequestState::Unchanged);
    let status = small_words(row.word.clone()).flex_none().pt(px(2.));
    let status = match row.state {
        RequestState::ToCheck if !on => status
            .px_2()
            .pb(px(2.))
            .rounded(theme::radius())
            .bg(c(theme::YOUR_TURN_BG))
            .text_color(c(theme::TEXT))
            .font_weight(FontWeight::SEMIBOLD),
        RequestState::Good => status.text_color(c(theme::SUCCESS)),
        _ => status,
    };
    let color = if good { theme::SUCCESS } else { theme::TEXT };
    let name = format!("{}. {}, {}", row.number, row.title, row.word);
    let title = div()
        .flex_1()
        .min_w_0()
        .child(row.title.clone())
        .children(row.moved.clone().map(small_words));
    let title = if on {
        title
            .font_family(theme::display())
            .text_size(theme::text_heading())
            .font_weight(FontWeight::SEMIBOLD)
    } else if good {
        title.text_color(c(theme::TEXT_SUBTLE))
    } else {
        title
    };
    let head = focusable(
        div()
            .id(("guided-request", point as usize))
            .flex()
            .items_start()
            .gap_2()
            .px_4()
            .pt(px(11.))
            .pb(px(if open.is_some() { 3. } else { 11. }))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(open.is_some()),
    )
    .child(
        div()
            .flex_none()
            .pt(px(3.))
            .child(icon_colored(row.icon, ICON, color)),
    )
    .child(
        div()
            .flex_none()
            .w(px(22.))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(row.number.to_string()),
    )
    .child(title)
    .child(status)
    .on_click(cx.listener(move |shell, _, _, cx| {
        select(shell, Selected::Request(point), cx);
    }));
    let id = SharedString::from(format!("guided-row-{point}"));
    let spot = row.selected.then(|| spot(shell, cx)).flatten();
    // As its button "…", which a note being written takes away.
    let has_menu = shown.can_answer
        && !shown.cut
        && open.is_some_and(|request| request.form.is_none() && !request.menu.is_empty());
    let line = line(id, edge, on);
    let line = if has_menu {
        by_right_click(line, Menu::ReviewRequest, cx)
    } else {
        line
    };
    line.children(spot)
        .child(head)
        .children(open.map(|request| body(shell, shown, request, cx)))
}

/// Brings the row that was just opened on screen.
fn spot(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.review.guided.reveal {
        return None;
    }
    let scroll = shell.review.guided.scroll.clone();
    let weak = cx.entity().downgrade();
    let found = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        window.defer(cx, move |_, cx| {
            let view = scroll.bounds();
            let margin = px(16.);
            let (over, under) = (
                view.top() + margin - bounds.top(),
                bounds.bottom() + margin - view.bottom(),
            );
            let mut to = scroll.offset();
            if over > px(0.) {
                to.y += over;
            } else if under > px(0.) {
                // A request higher than the column shows its beginning.
                to.y -= under.min(-over);
            }
            to.y = to.y.min(px(0.)).max(-scroll.max_offset().y);
            scroll.set_offset(to);
            let _ = weak.update(cx, |shell, cx| {
                shell.review.guided.reveal = false;
                cx.notify();
            });
        });
    };
    let mark = canvas(found, |_, (), _, _| {});
    Some(mark.absolute().size_full().into_any_element())
}

fn words(id: String, text: &str) -> Div {
    div()
        .min_w_0()
        .text_size(theme::text_secondary())
        .child(markdown(SharedString::from(id), text.to_owned()).selectable(true))
}

fn signs(signs: Vec<AnyElement>) -> Option<Div> {
    (!signs.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap_x(px(14.))
            .gap_y_1()
            .children(signs)
    })
}

fn body(shell: &Shell, shown: &Shown, request: &OpenRequest, cx: &mut Context<Shell>) -> Div {
    let id = request.point;
    let task = shell.review.guided.open.as_ref().map(|open| &open.task);
    let mut body = div()
        .flex()
        .flex_col()
        .gap_2()
        .pl(px(16. + INDENT))
        .pr_4()
        .pb(px(11.));
    if let Some(said) = &request.sent_back {
        let said = words(format!("guided-back-{id}"), &said.whole);
        body = body.child(said.text_color(c(theme::TEXT_SUBTLE)));
    }
    if let Some(said) = &request.asked {
        body = body.child(words(format!("guided-asked-{id}"), &said.whole));
    }
    if let Some(task) = task {
        let place = request.place.as_ref();
        let asked = points::signs(shell, task, id, "asked", place, &request.pictures, cx);
        body = body.children(signs(asked));
    }
    body = body.child(match &request.answer {
        Some(said) => words(format!("guided-answer-{id}"), &said.whole),
        None => small_words(request.answer_title.clone()),
    });
    if let Some((label, text)) = &request.proof {
        let proof = words(format!("guided-proof-{id}"), text).text_size(theme::text_meta());
        body = body.child(
            div()
                .id(("guided-proof-of", id as usize))
                .aria_label(label.clone())
                .flex()
                .items_start()
                .gap(px(6.))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(div().flex_none().pt(px(2.)).child(icon_colored(
                    AppIcon::CircleCheck,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                )))
                .child(proof.flex_1()),
        );
    }
    if let Some(task) = task {
        let pictures = points::signs(shell, task, id, "shown", None, &request.shown, cx);
        body = body.children(signs(pictures));
    }
    if let Some(agent) = &request.agent {
        let (icon, color) = match agent.passed {
            true => (AppIcon::CircleCheck, theme::SUCCESS),
            false => (AppIcon::CircleAlert, theme::DANGER),
        };
        let note = (agent.note.as_ref()).map(|note| words(format!("guided-agent-{id}"), note));
        body = body
            .child(sign(icon, color, agent.text.clone()).text_size(theme::text_secondary()))
            .children(note);
    }
    for (n, row) in request.criteria.iter().enumerate() {
        body = body.child(criterion(row, format!("guided-criterion-{id}-{n}"), cx));
    }
    if let Some(said) = &request.opinion {
        body = body.child(words(format!("guided-opinion-{id}"), &said.whole));
    }
    if let Some(form) = &request.form {
        return body.children(redo_form(shell, shown, form, cx));
    }
    body.children(gestures(shell, shown, request, cx))
}

/// A success criterion, with what an agent said of it.
pub(super) fn criterion(row: &CriterionRow, id: String, cx: &mut Context<Shell>) -> Div {
    let color = match row.passed {
        Some(true) => theme::SUCCESS,
        Some(false) => theme::DANGER,
        None => theme::TEXT_SUBTLE,
    };
    let points = row.points.clone().map(|(label, ids)| {
        focusable(
            div()
                .id(SharedString::from(format!("{id}-points")))
                .cursor_pointer()
                .rounded(theme::radius_tiny())
                .underline()
                .role(Role::Link)
                .aria_label(label.clone()),
        )
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(label)
        .on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(point) = ids.first() {
                select(shell, Selected::Request(*point), cx);
            }
        }))
    });
    let note = (row.note.as_ref()).map(|note| words(format!("{id}-note"), note));
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon_colored(row.icon, ICON_SMALL, color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(theme::text_secondary())
                        .child(row.text.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_x_2()
                        .child(small_words(row.said.clone()))
                        .children(points),
                )
                .children(note),
        )
}

fn gestures(
    shell: &Shell,
    shown: &Shown,
    request: &OpenRequest,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if !shown.can_answer || (request.main.is_empty() && request.menu.is_empty()) {
        return None;
    }
    let point = request.point;
    let buttons: Vec<_> = (request.main.iter())
        .map(|gesture| one(point, gesture, shown.cut, cx))
        .collect();
    let more =
        (!request.menu.is_empty() && !shown.cut).then(|| menu(shell, point, &request.menu, cx));
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .children(buttons)
            .children(more),
    )
}

fn one(point: u64, gesture: &RequestGesture, cut: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let kind = gesture.kind;
    let id = SharedString::from(format!("guided-{kind:?}").to_lowercase());
    let button = card_button(button(id, gesture.label.clone(), gesture.look));
    let key = match kind {
        PointGesture::Good => Some(GOOD_KEY),
        PointGesture::Redo | PointGesture::Complete => Some(REDO_KEY),
        _ => None,
    };
    let button = match key.filter(|_| !cut) {
        Some(key) => with_tooltip(button, trf("ui.shortcut.key", &[("key", key.to_owned())])),
        None => button,
    };
    let go = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        judge::act(shell, point, kind, window, cx);
    };
    if !gesture.enabled {
        return disabled(button);
    }
    match gesture.look {
        BtnKind::Primary => cut_notice::writing_main(button, cut, cx, go),
        _ => cut_notice::writing(button, cut, cx, go),
    }
}

/// "…": to look at it again.
fn menu(shell: &Shell, point: u64, menu: &[RequestGesture], cx: &mut Context<Shell>) -> Div {
    let label = (menu.iter())
        .map(|gesture| gesture.label.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let button = icon_button(
        "guided-request-more",
        AppIcon::More,
        label,
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| pickers::toggle(shell, Menu::ReviewRequest, cx)));
    let open = shell.open_menu == Some(Menu::ReviewRequest);
    let list = open.then(|| {
        let rows: Vec<_> = (menu.iter())
            .map(|gesture| {
                let kind = gesture.kind;
                let id = format!("guided-menu-{kind:?}").to_lowercase();
                let row = pickers::choice_row(
                    SharedString::from(id),
                    gesture.icon,
                    gesture.label.clone(),
                    None,
                );
                if !gesture.enabled {
                    return disabled(row);
                }
                row.on_click(cx.listener(move |shell, _, window, cx| {
                    judge::act(shell, point, kind, window, cx);
                }))
            })
            .collect();
        let list = pickers::menu_box("guided-request-menu").role(Role::Menu);
        let top = px(ICON_BUTTON + 4.);
        placed(shell, Menu::ReviewRequest, list.children(rows), Some(top))
    });
    div().relative().child(button).children(list)
}

fn redo_form(
    shell: &Shell,
    shown: &Shown,
    form: &RedoForm,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let field = shell.review.note_field()?;
    let open = shell.review.guided.open.as_ref()?;
    let project = shell.store.board_task(&open.task).map(project_of)?;
    let place = Some((&project, &open.task));
    let box_ = field.view(shell, &form.title, place, &form.picture, HOLD, cx);
    let save = low(button(
        "guided-note-save",
        form.save.clone(),
        BtnKind::Primary,
    ));
    let save = cut_notice::writing_main(save, shown.cut, cx, judge::save_note);
    let cancel = low(button(
        "guided-note-cancel",
        form.cancel.clone(),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(|shell, _, window, cx| judge::cancel_note(shell, window, cx)));
    let clip = Field::paperclip("guided-note-picture", &form.picture, HOLD.receive, cx);
    let microphone = field.microphone("guided-note-dictate", cx);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(box_)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(save)
                    .child(cancel)
                    .child(div().flex_1())
                    .child(microphone)
                    .child(clip),
            )
            .child(small_words(form.foot.clone())),
    )
}
