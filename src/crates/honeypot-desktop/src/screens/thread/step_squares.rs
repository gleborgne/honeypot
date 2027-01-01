//! The steps of the open task in its head: one small square each, and a card that tells the step
//! when the pointer rests on it.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::screens::board::measure as pieces;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::motion;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::board::{
    HeadTone, Measure, Mood, Row, StepDetail, StepSquare, StepState, squares,
};

/// The most on one line. With more, they are smaller, on two lines.
const LINE: usize = 16;
/// With more, a square would be too small to point at: one bar for all.
const MOST: usize = 80;
/// The width of the card of a step.
const CARD: f32 = 340.;
/// The width of that bar.
const BAR: f32 = 220.;

/// The colours of the squares on the background of the head.
struct Paint {
    /// Done, in progress, and the outline of what is to do.
    ink: Color,
    todo: Color,
    asks: Color,
    failed: Color,
    /// Around `asks` and `failed`, where the background is too close to them.
    edge: Option<Color>,
}

fn paint(tone: HeadTone, mood: Mood) -> Paint {
    match tone {
        HeadTone::Going => Paint {
            ink: theme::ON_GOING,
            todo: theme::ON_GOING_MUTED,
            asks: theme::HONEY,
            failed: theme::DANGER_BORDER,
            edge: None,
        },
        HeadTone::Yours => Paint {
            ink: theme::ON_ACCENT,
            todo: theme::ON_ACCENT_MUTED,
            asks: theme::ON_SCRIM,
            failed: theme::DANGER,
            edge: Some(theme::ON_ACCENT),
        },
        HeadTone::Quiet => Paint {
            ink: match mood {
                Mood::Good => theme::SUCCESS,
                _ => theme::RUNNING,
            },
            todo: theme::BORDER_STRONG,
            asks: theme::HONEY,
            failed: theme::DANGER,
            edge: None,
        },
    }
}

/// The side of a square, the space between two, and how many on a line.
fn sizes(count: usize) -> (f32, f32, usize) {
    match count > LINE {
        true => (11., 3., count.div_ceil(2)),
        false => (14., 4., LINE),
    }
}

/// The room the squares take.
pub(super) fn width(measure: &Measure) -> f32 {
    let count = measure.segments.len();
    if count > MOST {
        return BAR;
    }
    let (side, gap, per_line) = sizes(count);
    count.min(per_line) as f32 * (side + gap)
}

/// `faded`: nobody knows whether it is still true.
pub(super) fn step_squares(row: &Row, measure: &Measure, tone: HeadTone, faded: bool) -> Div {
    let all = squares(row, measure);
    if all.len() > MOST {
        return pieces::bar(measure, faded).flex_none().w(px(BAR));
    }
    let (side, gap, per_line) = sizes(all.len());
    let paint = paint(tone, measure.mood);
    let mut lines = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(gap))
        .when(faded, |s| s.opacity(FADED));
    for (y, line) in all.chunks(per_line).enumerate() {
        let line = (line.iter().enumerate()).map(|(x, one)| {
            let look = one.state.drawn_in(row.group);
            square(y * per_line + x, one, look, side, &paint).into_any_element()
        });
        lines = lines.child(div().flex().gap(px(gap)).children(line));
    }
    lines
}

pub(super) fn agent_steps(steps: &[StepSquare], tone: HeadTone) -> Div {
    let paint = paint(tone, Mood::Plain);
    div().flex().flex_none().gap_1().children(
        steps
            .iter()
            .enumerate()
            .map(|(ix, step)| square(ix, step, step.state, 14., &paint)),
    )
}

/// `look`: the state it is drawn with.
fn square(ix: usize, one: &StepSquare, look: StepState, side: f32, paint: &Paint) -> Stateful<Div> {
    let shape = div()
        .id(("step-square", ix))
        .flex_none()
        .size(px(side))
        .rounded(theme::radius_tiny())
        .role(Role::Image)
        .aria_label(one.tip.join(", "));
    let full = |shape: Stateful<Div>, color: Color| {
        shape
            .bg(c(color))
            .when_some(paint.edge, |s, edge| s.border_1().border_color(c(edge)))
    };
    let shape = match look {
        StepState::Done => shape.bg(c(paint.ink)),
        // A smaller full square in the outline: done, and still to check.
        StepState::ToCheck => shape
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(c(paint.ink))
            .child(
                div()
                    .size(px((side - 6.).max(4.)))
                    .rounded(theme::radius_tiny())
                    .bg(c(paint.ink)),
            ),
        StepState::Asks => full(shape, paint.asks),
        StepState::Failed => full(shape, paint.failed),
        StepState::Doing => shape
            .flex()
            .flex_col()
            .justify_end()
            .overflow_hidden()
            .border_1()
            .border_color(c(paint.ink))
            .child(div().w_full().h(relative(0.5)).bg(c(paint.ink))),
        StepState::Todo => shape.border_1().border_color(c(paint.todo)),
        StepState::Added => shape.border_1().border_dashed().border_color(c(paint.todo)),
    };
    let step = one.clone();
    shape.tooltip(move |_, cx| {
        let step = step.clone();
        cx.new(|_| StepCard { step }).into()
    })
}

/// What a step is, what is done about it and what came out of it, as far as it is known.
struct StepCard {
    step: StepSquare,
}

fn sign(state: StepState) -> (AppIcon, Color) {
    match state {
        StepState::Done => (AppIcon::CircleCheck, theme::SUCCESS),
        StepState::ToCheck => (AppIcon::InReview, theme::TEXT),
        StepState::Doing => (AppIcon::Play, theme::RUNNING),
        StepState::Asks => (AppIcon::Asking, theme::TEXT),
        StepState::Failed => (AppIcon::CircleX, theme::DANGER),
        StepState::Todo | StepState::Added => (AppIcon::Clock, theme::TEXT_SUBTLE),
    }
}

impl Render for StepCard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let StepSquare { state, tip, detail } = &self.step;
        let (name, color) = sign(*state);
        let head = div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon_colored(name, ICON_SMALL, color))
            .children(tip.first().cloned());
        let title = tip.get(1).cloned().map(|title| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(3)
                .text_ellipsis()
                .child(title)
        });
        let asked = (detail.asked.clone())
            .map(|asked| div().text_color(c(theme::TEXT_STRONG_MUTED)).child(asked));
        let part = |label: &str, text: &Option<String>| {
            text.clone().map(|text| {
                let label = div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(tr(label));
                div()
                    .flex()
                    .flex_col()
                    .pt_2()
                    .border_t_1()
                    .border_color(c(theme::BORDER))
                    .child(label)
                    .child(text)
            })
        };
        // One line alone is as wide as its words.
        let alone = tip.len() < 2 && *detail == StepDetail::default();
        let card = div()
            .flex()
            .flex_col()
            .gap_2()
            .map(|card| match alone {
                true => card.whitespace_nowrap().px_3().py_2(),
                false => card.w(px(CARD)).p_3(),
            })
            .rounded(theme::radius())
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .shadow(theme::shadow_floating())
            .font_family(theme::sans())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT))
            .child(head)
            .children(title)
            .children(asked)
            .children(part("ui.glance.square.now", &detail.now))
            .children(part("ui.glance.square.result", &detail.result));
        // Beside the pointer, which would cover its first words.
        motion::tip(div().pl(px(10.)).pt(px(16.)).child(card))
    }
}
