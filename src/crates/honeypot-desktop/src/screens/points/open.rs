//! An open point: what was asked, then each round with the answer, its proof and what the human
//! thought of it.

use gpui_kit::*;

use super::row::{self, meta, part};
use super::{form, show};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::description;
use honeypot_client::description as links;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{
    self as model, OpenPoint, PlaceWords, PointKey, PointRow, Round, Sight,
};

/// The names of the rounds, at the left of what is said.
const LABEL: f32 = 84.;

pub fn told(sight: &Sight<'_>, key: &PointKey) -> Option<OpenPoint> {
    match key {
        PointKey::Shared(id) => {
            let point = sight.task.points.iter().find(|p| p.id == *id)?;
            Some(model::open_point(sight, point))
        }
        PointKey::Private(id) => {
            let point = sight.private.iter().find(|p| &p.id == id)?;
            Some(model::open_private(sight, point))
        }
    }
}

fn line(label: String, last: bool, narrow: bool, words: Div) -> Div {
    let label = div()
        .flex_none()
        .text_color(c(if last {
            theme::TEXT
        } else {
            theme::TEXT_SUBTLE
        }))
        .child(label);
    let label = if last {
        label.font_weight(FontWeight::SEMIBOLD)
    } else {
        label
    };
    let words = words.flex().flex_col().gap_1().min_w_0();
    if narrow {
        return div().flex().flex_col().gap_1().child(label).child(words);
    }
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .child(label.w(px(LABEL)))
        .child(words.flex_1())
}

/// The words without their pictures: those are named under them.
fn words(
    shell: &Shell,
    sight: &Sight<'_>,
    id: SharedString,
    text: &str,
    cx: &mut Context<Shell>,
) -> Div {
    let text = (model::pictures(text).iter()).fold(text.to_owned(), |text, picture| {
        links::remove_link_lines(&text, &picture.file)
    });
    let task = sight.task;
    description::reading(shell, &id, &project_of(task), &task.id, text.trim(), cx)
}

fn signs(children: Vec<AnyElement>) -> Option<Div> {
    (!children.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .children(children)
    })
}

/// The words the point was about, when they are no longer where they were.
fn excerpt(place: &PlaceWords, key: &PointKey) -> Option<Div> {
    let quote = place.excerpt.clone().filter(|_| place.lost)?;
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(meta(model::at_first()))
            .child(
                div()
                    .pl_2()
                    .border_l_2()
                    .border_color(c(theme::BORDER_STRONG))
                    .font_family(theme::mono())
                    .text_size(theme::text_meta())
                    .child(selectable(part("point-excerpt", key), quote)),
            ),
    )
}

/// Under its title: everything that was said of it.
pub fn rounds(
    shell: &Shell,
    sight: &Sight<'_>,
    open: &OpenPoint,
    narrow: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = &open.key;
    let task = &sight.task.id;
    let place = (open.place.as_ref()).map(|place| row::place(task, key, place, cx));
    // The field has the text and its pictures: they are not there twice.
    let edits = form::edits(shell, task, key);
    let shown = (!edits)
        .then(|| row::pictures(shell, sight, "asked", key, &open.pictures, cx))
        .into_iter()
        .flatten();
    let text = (!open.titled && !edits).then(|| {
        let id = part("point-asked", key);
        words(shell, sight, id, &open.text, cx)
    });
    let asked = div()
        .children(text)
        .children(signs(place.into_iter().chain(shown).collect()))
        .children(open.place.as_ref().and_then(|place| excerpt(place, key)))
        .child(meta(open.asked_at.clone()));
    let mut page = div()
        .flex()
        .flex_col()
        .gap(px(if narrow { 12. } else { 10. }))
        .child(line(open.asked.clone(), false, narrow, asked));
    let last = open.rounds.len().saturating_sub(1);
    for (n, one) in open.rounds.iter().enumerate() {
        let said = round(shell, sight, key, n, one, n == last, cx);
        page = page.child(line(one.title.clone(), n == last, narrow, said));
    }
    let ended = open.ended.clone().map(|ended| {
        let to = open.moved_to.clone();
        let words = div().min_w_0().child(ended);
        let line = div().flex().flex_wrap().items_center().gap_2().child(words);
        line.children(to.map(|task| {
            let (_, label) = model::moved_to_task(1);
            low(button(part("point-moved", key), label, BtnKind::Secondary)).on_click(
                cx.listener(move |shell, _, window, cx| show(shell, &task, None, window, cx)),
            )
        }))
    });
    page.children(ended)
}

fn round(
    shell: &Shell,
    sight: &Sight<'_>,
    key: &PointKey,
    n: usize,
    round: &Round,
    last: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let name = |what: &str| part(&format!("point-{what}-{n}"), key);
    let quiet = |text: String| {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    };
    let mut page = div().children(round.sent.clone().map(quiet));
    if let Some(answer) = &round.answer {
        let said = words(shell, sight, name("answer"), &answer.text, cx);
        let of = format!("answer-{n}");
        let pictures = row::pictures(shell, sight, &of, key, &answer.pictures, cx);
        let proof = answer.proof.as_ref().map(|(label, text)| {
            div()
                .flex()
                .items_start()
                .gap(px(5.))
                .child(div().pt(px(3.)).child(icon_colored(
                    AppIcon::CircleCheck,
                    ICON_SMALL,
                    theme::SUCCESS,
                )))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(quiet(label.clone()))
                        .child(words(shell, sight, name("proof"), text, cx)),
                )
        });
        let said = div()
            .flex()
            .flex_col()
            .gap_1()
            .text_color(c(if last {
                theme::TEXT
            } else {
                theme::TEXT_SUBTLE
            }))
            .child(said)
            .children(proof)
            .children(signs(pictures));
        page = page
            .child(quiet(answer.head.clone()))
            .child(said)
            .children(answer.checked.clone().map(quiet));
    }
    page = page.children(round.waiting.clone().map(quiet));
    page.children(round.opinion.as_ref().map(|opinion| {
        div()
            .flex()
            .flex_col()
            .child(opinion.text.clone())
            .children(
                (opinion.note.as_ref()).map(|note| words(shell, sight, name("note"), note, cx)),
            )
    }))
}

/// The open point beside the list, on a large screen.
pub fn beside(
    shell: &Shell,
    sight: &Sight<'_>,
    row: &PointRow,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let open = told(sight, &row.key)?;
    let task = &sight.task.id;
    let cut = shell.store.cut_for(task).is_some();
    let writes = form::render(shell, task, &row.key, cx);
    // The list has the menu, and the other buttons: here, only what the reading leads to.
    let judge = honeypot_view::points::Gestures {
        main: (open.gestures.main.iter())
            .filter(|gesture| {
                use honeypot_view::points::PointGesture as G;
                matches!(gesture.kind, G::Good | G::Redo | G::Complete | G::Restore)
            })
            .cloned()
            .collect(),
        menu: Vec::new(),
    };
    let buttons = writes
        .is_none()
        .then(|| super::row::gestures(shell, task, &row.key, &judge, true, cut, cx));
    let edits = form::edits(shell, task, &row.key);
    let title = div()
        .flex()
        .flex_1()
        .min_w_0()
        .gap_3()
        .text_size(theme::text_heading())
        .children(row.number.map(|n| {
            div()
                .flex_none()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(n.to_string())
        }))
        .children((!edits).then(|| {
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.title.clone())
        }));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_4()
            .px(px(32.))
            .py(px(28.))
            .max_w(px(900.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(title)
                    .children(buttons.into_iter().flatten()),
            )
            .children(writes)
            .child(rounds(shell, sight, &open, false, cx)),
    )
}
