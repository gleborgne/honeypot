//! The small facts under the sentence of a card. What asks something of the human is written in
//! the colour of the text, the rest stays quiet.

use gpui_kit::*;

use super::Drawn;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Chip, ChipKind, Mood, Row, Say, chip_icon, chips};

/// `first` starts the line. `None` when there is nothing to say.
pub(super) fn line(drawn: &Drawn, row: &Row, say: &Say, first: Vec<AnyElement>) -> Option<Div> {
    let chips = chips(row, &drawn.scene, say.kind);
    if chips.is_empty() && first.is_empty() {
        return None;
    }
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(18.))
        .gap_y_1p5()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .children(first);
    Some(line.children(chips.into_iter().map(|chip| view(row, chip))))
}

fn view(row: &Row, chip: Chip) -> Div {
    let asks = matches!(chip.kind, ChipKind::ToDecide | ChipKind::PointsToDo);
    let color = match chip.mood {
        Mood::Alert => theme::DANGER,
        _ if asks => theme::TEXT,
        _ => theme::TEXT_SUBTLE,
    };
    div()
        .flex()
        .items_center()
        .min_w_0()
        .gap_1p5()
        .text_color(c(color))
        .children(chip_icon(chip.kind, &row.task).map(|name| icon(name, ICON_SMALL).flex_none()))
        .child(div().min_w_0().truncate().child(chip.text))
}
