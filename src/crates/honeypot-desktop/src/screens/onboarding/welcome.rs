//! The first page of the guide: the name, one button, and the hive with the agents found here.

use std::time::Duration;

use gpui_kit::*;

use super::{Step, go, is_running};
use crate::app::Shell;
use crate::harness_check;
use crate::window_bar::{SLIM, bar};
use honeypot_ui::components::*;
use honeypot_ui::honeycomb;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::guide::{Readiness, readiness};
use honeypot_view::honeycomb::{Cell, cells};

/// The hive is drawn for a height of 820, then scaled to the window.
const DRAWN: f32 = 820.;
const RADIUS: f32 = 134.;
/// Between two cells.
const GAP: f32 = 7.;
const LEFT: f32 = 620.;
/// The two cells that carry an agent, and where they go when the window is narrow.
const AGENTS: [Cell; 2] = [Cell { q: 1, r: -1 }, Cell { q: 1, r: 0 }];
const AGENTS_NARROW: [Cell; 2] = [Cell { q: 1, r: -1 }, Cell { q: 0, r: 1 }];
/// How long a cell takes to come, and how much later than the one before.
const COMES: f32 = 0.5;
const LATER: f32 = 0.06;

/// The two agents to name: those ready first.
fn two_agents() -> [(&'static str, Option<Readiness>); 2] {
    let health = harness_check::health();
    let state = |harness: &str| {
        let health = health.as_ref()?;
        let found = health.iter().find(|h| h.harness == harness);
        Some(found.map_or(Readiness::Missing, readiness))
    };
    let mut all = harness_check::KNOWN.map(|h| (h, state(h)));
    all.sort_by_key(|(_, state)| match state {
        Some(Readiness::Ready) => 0,
        Some(Readiness::SignedOut) => 1,
        _ => 2,
    });
    [all[0], all[1]]
}

fn agent(harness: &str, state: Option<Readiness>, scale: f32) -> Div {
    let status = match state {
        None => "ui.guide.welcome.looking",
        Some(Readiness::Ready) => "ui.guide.welcome.ready",
        Some(Readiness::SignedOut) => "ui.guide.welcome.signed_out",
        Some(Readiness::Missing) => "ui.guide.welcome.missing",
    };
    let circle = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(30. * scale))
        .rounded_full();
    let circle = if state == Some(Readiness::Ready) {
        circle.bg(c(theme::HONEY_READY)).child(icon_colored(
            AppIcon::Check,
            18. * scale,
            theme::ON_SCRIM,
        ))
    } else {
        circle
            .border_dashed()
            .border_2()
            .border_color(c(theme::ON_ACCENT).opacity(0.45))
    };
    div()
        .relative()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6. * scale))
        .pb(px(8. * scale))
        .text_color(c(theme::ON_ACCENT))
        .child(circle)
        .child(
            div()
                .font_family(theme::display())
                .text_size(theme::text_headline())
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .child(harness_check::label(harness).to_owned()),
        )
        .child(
            div()
                .text_size(theme::text_lead())
                .whitespace_nowrap()
                .child(tr(status)),
        )
}

/// Where the hive goes in this window, and the width it leaves to the words.
struct Place {
    scale: f32,
    /// The middle of the bee.
    x: f32,
    y: f32,
    agents: [Cell; 2],
    words: f32,
}

fn place(window: &Window) -> Place {
    let size = window.viewport_size();
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    let scale = (0.94 * height).clamp(740., 940.) / DRAWN;
    let cell = honeypot_view::honeycomb::width(RADIUS * scale);
    let x = LEFT + (310. * scale).max((width - LEFT) * 0.455);
    let narrow = x + 1.3 * cell > width;
    let x = if narrow { x.min(width - cell) } else { x };
    Place {
        scale,
        x,
        y: height / 2.,
        agents: if narrow { AGENTS_NARROW } else { AGENTS },
        words: (x - 0.5 * cell).min(LEFT),
    }
}

/// The honeycomb on the right: the bee, the agents, and cells to fill.
fn hive(place: &Place, window: &Window) -> Div {
    let width = f32::from(window.viewport_size().width);
    let Place { scale, x, y, .. } = *place;
    let radius = RADIUS * scale;
    let agents = two_agents();
    let total = COMES + LATER * 14.;
    // No cell under the words.
    let left = x - place.words - 0.3 * radius;
    let all = cells(radius, left, width - x + radius, 3);
    let drawn = all.into_iter().map(|cell| {
        let (dx, dy) = cell.middle(radius);
        let inner = radius - GAP * scale;
        let named = place.agents.iter().position(|a| *a == cell);
        let content = if cell == Cell::CENTER {
            honeycomb::cell(inner)
                .child(honeycomb::shape(c(theme::HONEY_LOGO), None))
                .child(img(honeypot_ui::logo::large_logo()).size(px(172. * scale)))
        } else if let Some(i) = named {
            let (harness, state) = agents[i];
            honeycomb::cell(inner)
                .child(honeycomb::shape(c(theme::HONEY_FULL), None))
                .child(agent(harness, state, scale))
        } else {
            let faint = c(theme::ON_SCRIM).opacity(0.2);
            honeycomb::cell(inner).child(honeycomb::shape(faint, None))
        };
        let delay = LATER * (cell.distance() + 4).min(14) as f32;
        let id = SharedString::from(format!("hive-{}-{}", cell.q, cell.r));
        let (at_x, at_y) = (x + dx, y + dy);
        content.with_animation(
            id,
            Animation::new(Duration::from_secs_f32(total)),
            move |cell, delta| {
                let t = ((delta * total - delay) / COMES).clamp(0., 1.);
                let t = 1. - (1. - t).powi(3);
                let now = inner * (0.86 + 0.14 * t);
                honeycomb::placed(
                    cell.w(px(honeypot_view::honeycomb::width(now)))
                        .h(px(2. * now)),
                    now,
                    (at_x, at_y),
                )
                .opacity(t)
            },
        )
    });
    div().absolute().inset_0().overflow_hidden().children(drawn)
}

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let start = focusable(
        div()
            .id("guide-start")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(52.))
            .px_6()
            .rounded(theme::radius_menu())
            .bg(c(theme::ON_ACCENT))
            .text_color(c(theme::ON_SCRIM))
            .text_size(theme::text_heading())
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.guide.welcome.start"))
            .hover(|s| s.opacity(0.88)),
    )
    .child(tr("ui.guide.welcome.start"))
    .child(icon(AppIcon::ChevronRight, ICON))
    .on_click(cx.listener(|shell, _, _, cx| go(shell, Step::Agents, cx)));
    // With a folder set already, there is no other one to bring.
    let existing = (!is_running(shell)).then(|| {
        focusable(
            div()
                .id("guide-existing")
                .py_2()
                .px_1()
                .rounded(theme::radius_small())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(tr("ui.guide.welcome.existing"))
                .underline()
                .hover(|s| s.opacity(0.7)),
        )
        .child(tr("ui.guide.welcome.existing"))
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.startup.root.existing = true;
            go(shell, Step::Root, cx);
        }))
    });
    let place = place(window);
    let words = div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .justify_center()
        .gap(px(22.))
        .w(px(place.words))
        .pt(px(24.))
        .pb(px(64.))
        .pl(px(72.))
        .pr_6()
        .text_color(c(theme::ON_ACCENT))
        .child(
            div()
                .max_w(px(440.))
                .text_size(theme::text_welcome())
                .line_height(relative(1.04))
                .font_weight(FontWeight::BOLD)
                .child(tr("ui.guide.welcome.title")),
        )
        .child(
            div()
                .max_w(px(500.))
                .font_family(theme::display())
                .text_size(theme::text_headline())
                .child(tr("ui.guide.welcome.lead")),
        )
        .child(
            div()
                .pt_2()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(18.))
                .child(start)
                .children(existing),
        );
    div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .bg(honeycomb::honey_page())
        .child(hive(&place, window))
        .child(bar(SLIM, div()))
        .child(words)
        .into_any_element()
}
