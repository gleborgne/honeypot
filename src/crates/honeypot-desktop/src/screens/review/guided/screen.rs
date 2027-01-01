//! The guided review as a whole: what everything on it says, then its two columns.

use std::time::Duration;

use gpui_kit::*;

use super::super::{back_button, review_head};
use super::{Guided, answering, can_answer, code_pane, column, drafts, foot, panels};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::layout;
use honeypot_ui::theme::{self, c};
use honeypot_view::review::{
    self as view, CodeBlock, Column, CorrectionsPanel, Foot, OpenPointsPanel, OpenRequest, Panel,
    Refusal,
};

/// Below this width the words are the short ones.
const NARROW: f32 = 1100.;
/// Below this one the code is under the requests.
const ONE_COLUMN: f32 = 900.;

/// Everything the screen says, worked out once for a draw.
pub(super) struct Shown {
    pub column: Column,
    pub request: Option<OpenRequest>,
    pub foot: Foot,
    pub corrections: Option<CorrectionsPanel>,
    pub open_points: Option<OpenPointsPanel>,
    pub code: Option<CodeBlock>,
    /// The service refused the last decision.
    pub refusal: Option<(view::Answering, Refusal)>,
    pub can_answer: bool,
    /// A panel took the place of the buttons of the bottom.
    pub panel: Option<Panel>,
    pub cut: bool,
}

impl Shown {
    fn of(shell: &Shell, open: &Guided, narrow: bool) -> Option<Self> {
        let review = open.review(shell, narrow)?;
        let panel = open.writing.panel;
        let corrections =
            (panel == Some(Panel::Corrections)).then(|| view::corrections_panel(&review));
        let asks = matches!(panel, Some(Panel::OpenPoints { .. }));
        let open_points = asks.then(|| view::open_points_panel(&review)).flatten();
        let refusal = open.refused.as_ref().map(|(asked, error)| {
            let of = answering(*asked);
            (of, view::refusal(&review, of, error))
        });
        Some(Self {
            column: view::column(&review),
            request: view::open_request(&review),
            foot: view::foot(&review),
            panel: panel.filter(|_| corrections.is_some() || open_points.is_some()),
            corrections,
            open_points,
            code: view::code(&review),
            refusal,
            can_answer: can_answer(shell, open),
            cut: shell.store.cut_for(&open.task).is_some(),
        })
    }
}

/// The two columns. `None`: the task is no longer known.
pub(in crate::screens::review) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    drafts::keep(shell, window, cx);
    let width = layout::viewport_width(window);
    let narrow = width < NARROW;
    let open = shell.review.guided.open.as_ref()?;
    let shown = Shown::of(shell, open, narrow)?;
    let single = width < ONE_COLUMN;
    let left = match single {
        true => width,
        false => layout::clamp_width(width, 380., 34., 560.),
    };
    let room = if single { width } else { width - left };
    let title = shell
        .store
        .board_task(&open.task)
        .map(|t| t.title.clone())
        .unwrap_or_default();
    let meter = shown
        .column
        .requests
        .as_ref()
        .and_then(|list| list.reading.as_ref())
        .map(|reading| progress(reading.label.clone(), reading.looked, reading.total));
    shell.review.changes.set_room(room);
    let head = review_head(shell, &title, shown.column.subtitle.clone(), cx).children(meter);
    let panel = (shown.panel.is_some()).then(|| panels::render(shell, &shown, cx));
    let requests = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(left))
        .min_h_0()
        .border_color(c(theme::BORDER))
        .bg(c(theme::BG))
        .child(head)
        .child(column::render(shell, &shown, cx))
        .children((shown.panel.is_none()).then(|| foot::render(shell, &shown, cx)))
        .child(shell.veils.unfolding("review-panel", theme::SURFACE, panel));
    let code = code_pane::render(shell, &shown, room, window, cx);
    Some(if single {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(requests.h(relative(0.6)).border_b_1())
            .child(code)
    } else {
        div()
            .size_full()
            .flex()
            .child(requests.h_full().border_r_1())
            .child(code)
    })
}

fn progress(label: String, looked: usize, total: usize) -> Div {
    let track = div().w_full().h(px(7.)).flex().gap(px(3.));
    let segment = || {
        div()
            .h_full()
            .rounded(theme::radius_tiny())
            .bg(c(theme::ON_ACCENT))
    };
    let bar = if total <= 12 {
        track.children((0..total).map(|i| {
            segment()
                .flex_1()
                .opacity(if i < looked { 1. } else { 0.18 })
        }))
    } else {
        track
            .relative()
            .child(segment().absolute().w_full().opacity(0.18))
            .child(segment().w(relative(looked as f32 / total as f32)))
    };
    div()
        .flex_none()
        .flex()
        .flex_col()
        .items_end()
        .gap_1()
        .min_w(px(110.))
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
        .child(bar)
}

/// Before the first reading: the title that is known, and a loader when it lasts.
pub(in crate::screens::review) fn waiting(
    shell: &Shell,
    title: &str,
    cx: &mut Context<Shell>,
) -> Div {
    let loader = div().child(spinner("review-wait")).with_animation(
        "review-wait-late",
        Animation::new(Duration::from_millis(600)),
        |loader, done| loader.opacity(if done < 0.7 { 0. } else { 1. }),
    );
    div()
        .size_full()
        .bg(c(theme::BG))
        .p_5()
        .flex()
        .items_start()
        .gap_3()
        .child(back_button(shell, cx, SquareKind::Outline))
        .child(div().pt(px(6.)).child(title_text(title)))
        .child(
            div()
                .pt(px(10.))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(loader),
        )
}

pub(super) fn title_text(text: &str) -> Div {
    div()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .line_height(relative(1.35))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.to_owned())
}

/// Words that say more, small and quiet.
pub(super) fn small_words(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}
