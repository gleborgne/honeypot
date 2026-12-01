//! Screen 3: kanban with 5 columns and ~50 cards, plus drag-and-drop between columns.

use crate::data::{Card, Column, TagKind, make_kanban};
use crate::theme::*;
use gpui_kit::*;

/// Payload carried while a card is being dragged.
#[derive(Clone)]
struct DragCard {
    card_id: usize,
    title: String,
}

/// The floating ghost rendered under the cursor during a drag.
struct DragGhost {
    title: String,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(238.))
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(c(INK))
            .bg(c(SURFACE))
            .text_color(c(INK))
            .opacity(0.9)
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.title.clone())
    }
}

pub struct KanbanView {
    columns: Vec<Column>,
}

impl KanbanView {
    pub fn new() -> Self {
        Self { columns: make_kanban(50) }
    }

    fn move_card(&mut self, card_id: usize, to: usize, cx: &mut Context<Self>) {
        let mut taken: Option<Card> = None;
        for col in &mut self.columns {
            if let Some(pos) = col.cards.iter().position(|c| c.id == card_id) {
                taken = Some(col.cards.remove(pos));
                break;
            }
        }
        if let Some(card) = taken {
            self.columns[to].cards.insert(0, card);
        }
        cx.notify();
    }
}

fn tag_style(kind: TagKind) -> (Hsla, Hsla) {
    match kind {
        TagKind::Wait => (c(0xFBEBC9), c(0x5A3A00)),
        TagKind::Info => (c(0xF1EFE9), c(0x3D3A34)),
        TagKind::Ok => (c(0xE3F1E8), c(0x1F5A37)),
        TagKind::Run => (c(0xEEF4FF), c(0x23468F)),
    }
}

fn card_view(card: &Card) -> Stateful<Div> {
    let steps = (0..7).map(|i| {
        let color = if i < card.done {
            c(SUCCESS)
        } else if i == card.done && card.done > 0 && card.done < 7 {
            c(RUNNING)
        } else {
            c(BORDER)
        };
        div().flex_1().h(px(5.)).rounded(px(3.)).bg(color)
    });
    let tags = card.tags.iter().map(|(label, kind)| {
        let (bg, fg) = tag_style(*kind);
        div().px(px(8.)).rounded_full().bg(bg).text_color(fg).text_size(px(12.)).child(label.clone())
    });
    let drag = DragCard { card_id: card.id, title: card.title.clone() };
    div()
        .id(("card", card.id))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(12.))
        .border_1()
        .border_color(c(BORDER))
        .bg(c(SURFACE))
        .text_color(c(INK))
        .cursor_pointer()
        .hover(|s| s.border_color(c(BORDER_STRONG)))
        .on_drag(drag, |d: &DragCard, _offset, _window, cx| {
            let title = d.title.clone();
            cx.new(|_| DragGhost { title })
        })
        .child(
            div()
                .text_size(px(12.))
                .text_color(c(MUTED_2))
                .child(format!("{} · {}", card.project, card.orchestration)),
        )
        .child(div().font_weight(FontWeight::SEMIBOLD).child(card.title.clone()))
        .child(div().flex().gap(px(3.)).children(steps))
        .child(div().flex().flex_wrap().gap_1p5().children(tags))
}

impl Render for KanbanView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total: usize = self.columns.iter().map(|c| c.cards.len()).sum();
        let columns = self.columns.iter().enumerate().map(|(ix, col)| {
            div()
                .id(("column", ix))
                .flex_none()
                .w(px(262.))
                .h_full()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(14.))
                .bg(c(COLUMN_BG))
                .drag_over::<DragCard>(|style, _, _, _| style.bg(c(0xE6E3DA)))
                .on_drop(cx.listener(move |this, d: &DragCard, _, cx| this.move_card(d.card_id, ix, cx)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(div().size(px(8.)).rounded_full().bg(c(col.color)))
                        .child(col.name)
                        .child(div().flex_1())
                        .child(div().font_weight(FontWeight::NORMAL).text_color(c(MUTED)).child(col.cards.len().to_string())),
                )
                .child(
                    div()
                        .id(("cards", ix))
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .overflow_y_scroll()
                        .children(col.cards.iter().map(card_view)),
                )
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(BG))
            .child(
                div()
                    .px_6()
                    .pt_5()
                    .pb_3()
                    .flex()
                    .items_baseline()
                    .gap_4()
                    .child(div().text_size(px(26.)).font_weight(FontWeight::SEMIBOLD).child("Kanban"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(c(MUTED))
                            .child(format!("{total} cartes · glisser une carte pour la déplacer")),
                    ),
            )
            .child(
                div()
                    .id("board")
                    .flex_1()
                    .min_h_0()
                    .overflow_x_scroll()
                    .px_6()
                    .pb_6()
                    .child(div().h_full().flex().gap(px(14.)).items_start().children(columns)),
            )
    }
}
