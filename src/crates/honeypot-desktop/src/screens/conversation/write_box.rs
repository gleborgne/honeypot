//! The message box of a task: a card, or one line of it in a low window.

use gpui_kit::*;

use super::{Composer, WriteTo, image_chips, pick_files, sending, slash_menu, text_input};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// Side of the buttons, in the card and in the folded line.
const BUTTON: f32 = 36.;
const LINE_BUTTON: f32 = 32.;
/// What the field keeps in a narrow line, so that it still says what it is for.
const LINE_FIELD: f32 = 160.;

/// What a page adds to the buttons of its message box.
#[derive(Default)]
pub struct Extras {
    /// After the paperclip.
    pub left: Vec<AnyElement>,
    /// Before "send".
    pub right: Vec<AnyElement>,
    /// Nobody would take the message: the text is kept, nothing is sent, and this says why.
    pub kept: Option<SharedString>,
}

impl Composer {
    /// Side of the square buttons of its box.
    pub fn button(&self) -> Pixels {
        px(if self.folded() { LINE_BUTTON } else { BUTTON })
    }
}

/// The message box of a task: a card with the text on top, the paperclip and "send" under it.
/// Folded, the same things on one line.
pub fn write_box(
    composer: &Composer,
    id: &'static str,
    to: &WriteTo,
    extras: Extras,
    cx: &mut Context<Shell>,
) -> Div {
    let folded = composer.folded();
    let side = composer.button();
    let send = to.clone();
    let attach = square_button(
        SharedString::from(format!("{id}-attach")),
        AppIcon::Attach,
        vec![tr("ui.icons.attach_image")],
        SquareKind::Ghost,
    )
    .size(side);
    let attach = composer.while_free(attach, cx, to, |to, _, window, cx| {
        pick_files(to.clone(), window, cx)
    });
    let send_id = SharedString::from(format!("{id}-send"));
    let send_button = square_button(
        send_id.clone(),
        AppIcon::MoveUp,
        vec![tr("ui.chats.send")],
        SquareKind::Primary,
    )
    .size(side);
    let microphone = composer.microphone(id, Some(side), cx);
    let kept = extras.kept;
    let send_button = if composer.is_sending() {
        sending::turning(square_ground(send_id).size(side), id)
    } else if kept.is_some() {
        disabled(send_button)
    } else {
        send_button.on_click(cx.listener(move |shell, _, window, cx| send.send(shell, window, cx)))
    };
    let input = slash_menu::around(
        text_input(composer, to, cx).appearance(false),
        composer,
        to,
        cx,
    );
    let card = div()
        .flex()
        .flex_none()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(if composer.is_sending() {
            theme::BORDER
        } else {
            theme::BORDER_STRONG
        }))
        .bg(c(if composer.is_sending() {
            theme::SURFACE_SOFT
        } else {
            theme::SURFACE
        }));
    let card = if folded {
        let left = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .child(attach)
            .child(microphone)
            .children(extras.left);
        // The field is drawn first, then set at the right of the buttons: Tab reaches it first,
        // as in the open card. Otherwise the box would open on a button, with the field behind.
        let line = div()
            .flex()
            .flex_row_reverse()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .child(div().flex_1().min_w(px(LINE_FIELD)).child(input))
            .child(left);
        card.items_center()
            .gap_1p5()
            .p(px(3.))
            .child(line)
            .children(extras.right)
            .child(send_button)
    } else {
        let left = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(attach)
            .child(microphone)
            .children(extras.left);
        let right = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_2()
            .children(extras.right)
            .child(send_button);
        card.flex_col()
            .children(image_chips(composer, id, to, cx).map(|chips| chips.px_3().pt_3()))
            .child(div().min_w_0().px_1().pt_1p5().child(input))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .pb_2()
                    .child(left)
                    .child(right),
            )
    };
    let view = composer.boxed(card, cx);
    let Some(kept) = kept.filter(|_| !folded) else {
        return view;
    };
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(view)
        .child(muted(kept).px(px(10.)))
}
