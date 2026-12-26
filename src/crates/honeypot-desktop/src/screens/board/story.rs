//! "What happened?": what the concierge tells of the tasks since the last visit, asked when the
//! human wants it, unfolded in the band.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Drawn, meta};
use crate::app::Shell;
use honeypot_client::{ClientError, ClientResult, WhatHappened};
use honeypot_ui::components::*;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Asked, Told, ToldState, told};
use honeypot_view::concierge as vm;

/// The longest line that is still easy to read.
const TEXT_MAX: f32 = 900.;

/// The concierge is on, and the service is there to ask it.
pub(super) fn can_ask(drawn: &Drawn) -> bool {
    let view = drawn.shell.store.concierge.as_ref();
    drawn.cut.is_none() && view.is_some_and(|view| vm::panel(view).is_some())
}

/// `None`: not asked, or closed.
pub(super) fn of(drawn: &Drawn) -> Option<Told> {
    let asked = drawn.shell.board.story.as_ref()?;
    told(asked, &drawn.scene).filter(|_| can_ask(drawn))
}

/// Asks once at a time. The text already there stays while another one is written.
pub(super) fn ask(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let before = match shell.board.story.take() {
        Some(Asked::Told(happened, at)) => Some((happened, at)),
        Some(Asked::Asking { before }) => {
            shell.board.story = Some(Asked::Asking { before });
            return;
        }
        _ => None,
    };
    shell.board.story = Some(Asked::Asking { before });
    shell.call(
        window,
        cx,
        |client| Ok(client.what_happened(None)),
        |shell, answer, _, cx| {
            answered(shell, answer);
            cx.notify();
        },
    );
    cx.notify();
}

fn answered(shell: &mut Shell, answer: ClientResult<WhatHappened>) {
    // Closed while it was written: it stays closed.
    if shell.board.story.is_none() {
        return;
    }
    shell.board.story = Some(match answer {
        Ok(happened) => Asked::Told(happened, shell.store.scene().now),
        Err(error) => Asked::Refused(error),
    });
}

/// `--screen board-told` and `board-told-refused`: the text, or why there is none.
pub(super) fn demo(shell: &mut Shell, refused: bool) {
    shell.board.story = Some(Asked::Asking { before: None });
    let answer = if refused {
        Err(ClientError::ConciergeUnavailable("budget".into()))
    } else {
        shell.store.client.what_happened(None)
    };
    answered(shell, answer);
}

pub(super) fn view(told: Told, cx: &mut Context<Shell>) -> Div {
    let asking = told.state == ToldState::Asking;
    let text = match told.state {
        // Asked again: the text before is still there to read.
        ToldState::Told | ToldState::Asking if told.author.is_some() => {
            markdown("story-text", told.text)
                .selectable(true)
                .text_size(theme::text_body())
                .on_link_click(open_link(cx.entity().downgrade()))
                .into_any_element()
        }
        ToldState::Unavailable => div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(AppIcon::CircleAlert, ICON_SMALL))
            .child(div().min_w_0().child(told.text))
            .into_any_element(),
        _ => muted(told.text).into_any_element(),
    };
    let again = told.again.map(|label| {
        icon_button("story-again", AppIcon::Refresh, label, IconBtnKind::Ghost)
            .on_click(cx.listener(|this, _, window, cx| ask(this, window, cx)))
    });
    let asking = asking.then(|| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(ICON_BUTTON))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(spinner("story-spinner"))
    });
    let close = icon_button(
        "story-close",
        AppIcon::Close,
        told.close,
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.board.story = None;
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap_1p5()
        .mt_1()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(div().w_full().max_w(px(TEXT_MAX)).child(text))
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1p5()
                .children(told.author.map(meta))
                .children(told.changed.map(meta))
                .children(again)
                .children(asking)
                .child(close),
        )
}

/// A task of the text opens; the view only makes a link of the ones the Board knows.
pub(super) fn open_link(
    weak: WeakEntity<Shell>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    move |url, _, window, cx| {
        if let Some(task) = vm::parse_task_link(url).map(TaskId::from) {
            let weak = weak.clone();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |shell, cx| shell.open_task(&task, window, cx));
            });
        }
    }
}
