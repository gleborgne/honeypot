//! "The team": one row for each agent, when it worked and when it waited, from the start of the
//! team to now. A click on a row opens the conversation of the agent.

use gpui_kit::*;
use honeypot_core::{AgentRef, ExecutionId};

use super::panes::shows;
use super::team_page::{frame, small, titled};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, Color, c};
use honeypot_view::tabs::Tab;
use honeypot_view::team::{Lane, LaneKind, MIN_SEGMENT, NOW_AT, Segment, Timeline};

/// The name of an agent at the left, and what it does at the right.
const SIDE: f32 = 150.;
const GAP: f32 = 16.;
/// With less room, the name and the words go above the line of the agent.
const ROOM: f32 = 620.;
const ROW: f32 = 52.;
const BAR: f32 = 14.;
/// A wait is thinner: nothing was done.
const WAIT: f32 = 4.;
/// The mark of what ended, after the work.
const MARK: f32 = 10.;

/// `width`: the room of the card.
pub(super) fn card(
    run: &ExecutionId,
    timeline: &Timeline,
    width: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let wide = width - 2. * 20. >= ROOM;
    let mut rows = div().flex().flex_col().child(hours(timeline, wide));
    for lane in &timeline.lanes {
        rows = rows.child(row(run, lane, timeline.now, wide, cx));
    }
    let legend = timeline.legend.iter().map(|(kind, text)| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(swatch(*kind))
            .child(small(text.clone()))
    });
    frame(false)
        .gap(px(14.))
        .child(titled(timeline.title.clone(), timeline.when.clone()))
        .child(rows)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(18.))
                .gap_y_1()
                .children(legend),
        )
}

/// The hours over the rows. The first one starts at its place, the others are centred on theirs.
fn hours(timeline: &Timeline, wide: bool) -> Div {
    let marks = timeline.marks.iter().map(|mark| {
        let text = small(mark.text.clone()).whitespace_nowrap();
        let place = div().absolute().top_0().left(relative(mark.at));
        if mark.at == 0. {
            place.child(text)
        } else {
            // A box without width, whose content overflows the same on both sides.
            place.w_0().flex().justify_center().child(text.flex_none())
        }
    });
    let line = div()
        .relative()
        .flex_1()
        .min_w_0()
        .h(px(26.))
        .children(marks);
    let side = || div().flex_none().w(px(SIDE));
    let axis = div().flex().gap(px(GAP));
    if wide {
        axis.child(side()).child(line).child(side())
    } else {
        axis.child(line)
    }
}

fn row(
    run: &ExecutionId,
    lane: &Lane,
    now: Option<f32>,
    wide: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let tab = Tab::Agent(AgentRef {
        execution: run.clone(),
        agent: lane.id.clone(),
    });
    let name = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_1()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .child(lane.name.clone()),
        )
        .children(lane.model.clone().map(small));
    let words = div()
        .min_w_0()
        .line_clamp(2)
        .text_ellipsis()
        .text_size(theme::text_secondary())
        .text_color(c(if lane.failed {
            theme::DANGER
        } else {
            theme::TEXT
        }))
        .child(lane.words.clone());
    let bars = lane.segments.iter().enumerate();
    let bars = bars.map(|(ix, segment)| bar(&lane.id, ix, segment));
    let line = div()
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        // The rows touch: the line of now goes through all of them.
        .children(now.map(|at| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(at))
                .w(px(1.))
                .bg(c(theme::BORDER_STRONG))
        }))
        .child(div().relative().w_full().h(px(BAR)).children(bars));
    let row = focusable(
        div()
            .id(SharedString::from(format!("team-lane-{}", lane.id)))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{}. {}", lane.spoken, lane.open))
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .on_click(shows(&tab, cx)),
    );
    if wide {
        let side = || div().flex().flex_none().items_center().w(px(SIDE)).py_1();
        return row
            .flex()
            .min_h(px(ROW))
            .gap(px(GAP))
            .child(side().child(name))
            .child(line)
            .child(side().child(words));
    }
    row.flex()
        .flex_col()
        .pt_2()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .justify_between()
                .gap_x_3()
                .child(name)
                .child(words),
        )
        .child(line.min_h(px(34.)))
}

fn color(kind: LaneKind) -> Color {
    match kind {
        LaneKind::Works => theme::RUNNING,
        LaneKind::Waits => theme::PLACEHOLDER,
        LaneKind::Done => theme::SUCCESS,
        LaneKind::Failed => theme::DANGER,
    }
}

/// A piece of a row, at its place.
fn bar(lane: &str, ix: usize, segment: &Segment) -> AnyElement {
    let place = div()
        .id(SharedString::from(format!("team-bar-{lane}-{ix}")))
        .absolute()
        .top_0()
        .h(px(BAR));
    // What lasts until now is as wide as it can be drawn, and never goes past the line of now.
    // A mark stays at the hour it says, also when the agent was restarted since.
    let lasts = matches!(segment.kind, LaneKind::Works | LaneKind::Waits);
    let place = match lasts && segment.to >= NOW_AT {
        true => place.right(relative(1. - segment.to)),
        false => place.left(relative(segment.from)),
    };
    let place = match segment.kind {
        LaneKind::Works => place
            .w(relative(segment.to - segment.from))
            .min_w(px(MIN_SEGMENT))
            .rounded(theme::radius_tiny())
            .bg(c(color(segment.kind))),
        // As high as the others for the pointer, thin for the eye.
        LaneKind::Waits => place
            .w(relative(segment.to - segment.from))
            .min_w(px(MIN_SEGMENT))
            .flex()
            .items_center()
            .child(dashes().w_full()),
        LaneKind::Done | LaneKind::Failed => place
            .w(px(MARK))
            .rounded(theme::radius_tiny())
            .bg(c(color(segment.kind))),
    };
    match &segment.tip {
        Some(tip) => with_tooltip(place, tip.clone().into()).into_any_element(),
        None => place.into_any_element(),
    }
}

/// A dashed line: 4 px drawn, 4 px left.
fn dashes() -> Canvas<()> {
    canvas(
        |_, _, _| {},
        |bounds, (), window, _| {
            let ink = c(color(LaneKind::Waits));
            let (mut x, end) = (bounds.left(), bounds.right());
            while x < end {
                let width = px(WAIT).min(end - x);
                let dash = Bounds::new(point(x, bounds.top()), size(width, px(WAIT)));
                window.paint_quad(fill(dash, ink));
                x += px(2. * WAIT);
            }
        },
    )
    .h(px(WAIT))
}

fn swatch(kind: LaneKind) -> Div {
    let swatch = div().flex_none();
    match kind {
        LaneKind::Waits => swatch.w(px(20.)).child(dashes().w_full()),
        LaneKind::Works => swatch
            .w(px(18.))
            .h(px(8.))
            .rounded(theme::radius_tiny())
            .bg(c(color(kind))),
        LaneKind::Done | LaneKind::Failed => swatch
            .w(px(6.))
            .h(px(8.))
            .rounded(theme::radius_tiny())
            .bg(c(color(kind))),
    }
}
