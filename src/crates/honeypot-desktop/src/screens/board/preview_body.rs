//! What a preview tells: what is asked, one line for each agent, and the last facts. The one that
//! floats and the one on the right share it.

use gpui_kit::*;
use honeypot_ui::i18n::tr;

use super::meta;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{AgentLine, FactLine, FactSign, Led, Preview};

/// The hour of a fact.
const WHEN_WIDTH: f32 = 44.;

/// Everything under the first line, in parts a line separates. `still`: nobody knows whether the
/// agents go on, so nothing turns.
pub(super) fn parts(preview: &Preview, still: bool) -> Vec<AnyElement> {
    let mut parts: Vec<AnyElement> = Vec::new();
    let mut add = |part: Div, line: bool| {
        if line && !parts.is_empty() {
            let rule = div().h(px(1.)).flex_none().bg(c(theme::BORDER));
            parts.push(rule.into_any_element());
        }
        parts.push(part.into_any_element());
    };
    if let Some(quote) = &preview.quote {
        add(quoted(quote), false);
    }
    let asked = preview.to_decide.iter().map(|led| (AppIcon::Asking, led));
    let points = preview.points.iter().map(|led| (AppIcon::Points, led));
    let asks: Vec<Div> = asked
        .chain(points)
        .map(|(name, led)| {
            div()
                .flex()
                .gap_1p5()
                .child(div().flex_none().pt(px(3.)).child(icon(name, ICON_SMALL)))
                .child(div().flex_1().min_w_0().child(led_text(led, true)))
        })
        .collect();
    if !asks.is_empty() {
        add(div().flex().flex_col().gap_1p5().children(asks), false);
    }
    if !preview.agents.is_empty() {
        let agents = preview.agents.iter().enumerate();
        let agents = agents.map(|(ix, agent)| agent_line(ix, agent, still));
        let more = preview.more_agents.clone();
        let more = more.map(|more| meta(more).pl(px(ICON + 9.)));
        let agents = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .children(agents)
            .children(more);
        add(agents, true);
    }
    if !preview.facts.is_empty() {
        let facts = preview.facts.iter().map(fact);
        add(div().flex().flex_col().gap(px(7.)).children(facts), true);
    }
    parts
}

fn quoted(quote: &honeypot_view::board::Say) -> Div {
    let by = quote.quoted.as_ref().map(|by| meta(by.words.clone()));
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(quote.text.clone())
        .children(by)
}

/// "To decide: keep the old shortcut?": the words that name the subject stand out, or step back
/// when they only announce the step on.
pub(super) fn led_text(led: &Led, strong: bool) -> StyledText {
    let style = if strong {
        HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        }
    } else {
        HighlightStyle {
            color: Some(c(theme::TEXT_SUBTLE)),
            ..HighlightStyle::default()
        }
    };
    let text = format!("{} {}", led.lead, led.text);
    StyledText::new(text).with_highlights([(0..led.lead.len(), style)])
}

fn agent_line(ix: usize, agent: &AgentLine, still: bool) -> Div {
    let sign = if agent.circles {
        icon_colored(AppIcon::InCircles, ICON, theme::DANGER).into_any_element()
    } else if !agent.working {
        icon_colored(AppIcon::Clock, ICON, theme::TEXT_SUBTLE).into_any_element()
    } else if still {
        status_dot(Some(theme::RUNNING))
            .opacity(FADED)
            .into_any_element()
    } else {
        div()
            .text_color(c(theme::RUNNING))
            .child(spinner(("preview-agent", ix)))
            .into_any_element()
    };
    let rest = agent.after_name();
    let name = agent.text.len() - rest.len();
    let highlights = [
        (
            0..name,
            HighlightStyle {
                font_weight: Some(FontWeight::MEDIUM),
                ..HighlightStyle::default()
            },
        ),
        (
            name..agent.text.len(),
            HighlightStyle {
                color: Some(c(theme::TEXT_SUBTLE)),
                ..HighlightStyle::default()
            },
        ),
    ];
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(ICON))
                .child(sign),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(StyledText::new(agent.text.clone()).with_highlights(highlights)),
        )
        .children(agent.since.clone().map(|since| meta(since).flex_none()))
}

fn fact(fact: &FactLine) -> Div {
    let (name, color) = match fact.sign {
        FactSign::TestsPassed | FactSign::Done => (AppIcon::CircleCheck, theme::SUCCESS),
        FactSign::TestsFailed => (AppIcon::CircleX, theme::DANGER),
        FactSign::Document => (AppIcon::FileRead, theme::TEXT_SUBTLE),
    };
    let mut text = fact.text.clone();
    let mut quiet = None;
    if let Some(note) = &fact.note {
        let from = text.len();
        text = format!("{text}, {note}");
        let style = HighlightStyle {
            color: Some(c(theme::TEXT_SUBTLE)),
            ..HighlightStyle::default()
        };
        quiet = Some((from..text.len(), style));
    }
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            meta(fact.when.clone())
                .flex_none()
                .min_w(px(WHEN_WIDTH))
                .pt(px(1.)),
        )
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon_colored(name, ICON, color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(StyledText::new(text).with_highlights(quiet)),
        )
}

/// Opening a request never answers it. The task page checks the live requests again.
pub(super) fn attention(
    id: &honeypot_core::TaskId,
    preview: &Preview,
    reading: bool,
    cx: &mut Context<crate::app::Shell>,
) -> Div {
    let task = id.clone();
    let action = preview.request.clone().filter(|_| !reading).map(|request| {
        button(
            format!("preview-request-{id}"),
            tr("ui.board.see_request"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            if shell
                .store
                .inbox
                .iter()
                .any(|d| d.task == task && d.id == request)
            {
                shell.open_task(&task, window, cx);
                shell.board.selected_request = Some(request.clone());
            }
        }))
    });
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap_1()
        .children(
            preview
                .warning
                .clone()
                .map(|text| super::meta(text).text_color(c(theme::DANGER))),
        )
        .children(preview.parallel.clone().map(super::meta))
        .children(action)
}
