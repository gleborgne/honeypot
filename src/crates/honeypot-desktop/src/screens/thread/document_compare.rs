//! Two versions of a document in one text: what came is green, what left is struck through, what
//! did not change is folded.

use gpui_kit::*;

use super::document_links::dressed;
use super::document_state::marked;
use super::document_text::title_place;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{
    BlockKind, Compared, ComparedPart, Drawn, Run, Shown, WordChange, compared_outline,
};
use honeypot_view::tabs::Tab;

pub(super) fn text(shell: &Shell, tab: &Tab, compared: &Compared, cx: &mut Context<Shell>) -> Div {
    let titles = compared_outline(compared);
    let mut column = div()
        .flex()
        .flex_col()
        .min_w_0()
        .text_size(theme::text_lead())
        .line_height(relative(1.6));
    let mut last = None;
    for (ix, part) in compared.parts.iter().enumerate() {
        let shown = part.shown();
        let kind = kind(part, shown.as_ref());
        let gap = match (last, kind) {
            (None, _) => 0.,
            (Some(BlockKind::Point), BlockKind::Point) => 4.,
            (Some(_), BlockKind::Title(_)) => 26.,
            (Some(BlockKind::Title(_)), _) => 12.,
            _ => 18.,
        };
        last = Some(kind);
        let title = titles.iter().position(|title| title.block == ix);
        let mark = title.map(|title| marked(shell, tab, title_place(title)));
        let view = match (part, shown) {
            (ComparedPart::Same { label, text }, _) => same(shell, tab, ix, label, text, cx),
            (ComparedPart::Heading(text), _) => plain(shell, ix, "", text, cx),
            (_, Some(Shown::Words(drawn))) => words(&drawn).into_any_element(),
            (_, Some(Shown::Blocks { removed, added })) => {
                let removed = removed.map(|text| {
                    tinted(theme::DANGER, 0.09).child(plain(shell, ix, "removed", &text, cx))
                });
                let added = added.map(|text| {
                    tinted(theme::SUCCESS, 0.15).child(plain(shell, ix, "added", &text, cx))
                });
                let both = div().flex().flex_col().gap_1p5();
                both.children(removed).children(added).into_any_element()
            }
            (_, None) => continue,
        };
        column = column.child(
            div()
                .relative()
                .min_w_0()
                .mt(px(gap))
                .children(mark)
                .child(view),
        );
    }
    column
}

fn kind(part: &ComparedPart, shown: Option<&Shown>) -> BlockKind {
    match (part, shown) {
        (ComparedPart::Heading(_), _) => BlockKind::Title(2),
        (_, Some(Shown::Words(drawn))) => drawn.kind,
        (_, Some(Shown::Blocks { .. })) => BlockKind::Code,
        _ => BlockKind::Text,
    }
}

/// Markdown as it reads.
fn plain(
    shell: &Shell,
    part: usize,
    side: &str,
    text: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let id = SharedString::from(format!("compared-{part}{side}"));
    dressed(markdown(id, text.to_owned()), shell, cx).into_any_element()
}

fn tinted(color: theme::Color, strength: f32) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded(theme::radius_small())
        .bg(c(color).opacity(strength))
}

/// "3 parts without a change", unfolded by a click.
fn same(
    shell: &Shell,
    tab: &Tab,
    part: usize,
    label: &str,
    text: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let open = shell.thread.page(tab).paper.unfolded.contains(&part);
    let page = tab.clone();
    let head = focusable(
        div()
            .id(("compared-same", part))
            .flex()
            .items_center()
            .gap_2()
            .rounded(theme::radius_tiny())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.to_owned())
            .aria_expanded(open)
            .hover(|s| s.text_color(c(theme::TEXT)))
            .on_click(cx.listener(move |shell, _, _, cx| {
                let unfolded = &mut shell.thread.page_mut(&page).paper.unfolded;
                if !unfolded.remove(&part) {
                    unfolded.insert(part);
                }
                cx.notify();
            })),
    )
    .child(icon(AppIcon::Unfold, ICON))
    .child(label.to_owned());
    let mut view = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(div().flex().child(head));
    if open {
        view = view.child(plain(shell, part, "same", text, cx));
    }
    view.into_any_element()
}

fn words(drawn: &Drawn) -> Div {
    let line = div().flex_1().min_w_0().child(run_text(&drawn.runs));
    match drawn.kind {
        BlockKind::Title(level) => {
            line.font_weight(FontWeight::SEMIBOLD)
                .text_size(if level <= 2 {
                    theme::text_heading()
                } else {
                    theme::text_lead()
                })
        }
        BlockKind::Point => {
            let sign = match &drawn.number {
                Some(number) => div().child(number.clone()),
                None => div().h(relative(1.)).child(
                    div()
                        .mt(px(10.))
                        .ml(px(5.))
                        .size(px(5.))
                        .rounded_full()
                        .bg(c(theme::PLACEHOLDER)),
                ),
            };
            div()
                .flex()
                .items_start()
                .child(sign.flex_none().w(px(20.)))
                .child(line)
        }
        _ => line,
    }
}

fn run_text(runs: &[Run]) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    let mut last = WordChange::Same;
    for run in runs {
        // The words that came never touch the ones that left.
        let replaced = last == WordChange::Removed && run.change == WordChange::Added;
        if replaced && !text.ends_with(' ') {
            text.push(' ');
        }
        last = run.change;
        let start = text.len();
        text.push_str(&run.text);
        let mut style = HighlightStyle {
            font_weight: run.bold.then_some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        };
        match run.change {
            WordChange::Same => {
                style.background_color = run.code.then(|| c(theme::SURFACE_MUTED));
            }
            WordChange::Added => {
                style.background_color = Some(c(theme::SUCCESS).opacity(0.15));
            }
            WordChange::Removed => {
                style.color = Some(c(theme::TEXT_SUBTLE));
                style.background_color = Some(c(theme::DANGER).opacity(0.09));
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                });
            }
        }
        marks.push((start..text.len(), style));
    }
    StyledText::new(text).with_highlights(marks)
}
