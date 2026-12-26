//! The digest the concierge publishes each day at its hour, unfolded in the band "Since your last
//! visit". It says when it was published; "What happened?" is another text, asked on the spot.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use honeypot_client::concierge::ConciergeView;
use jiff::tz::TimeZone;

use super::{Drawn, meta, story};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::concierge::{self as vm, Refresh};

/// The longest line that is still easy to read.
const TEXT_MAX: f32 = 900.;

/// `None`: the concierge is off, or this service has none.
fn concierge<'a>(drawn: &Drawn<'a>) -> Option<(&'a ConciergeView, vm::Panel<'a>)> {
    let view = drawn.shell.store.concierge.as_ref()?;
    Some((view, vm::panel(view)?))
}

/// The button that shows the digest, and folds it.
pub(super) fn toggle(drawn: &Drawn, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let (_, panel) = concierge(drawn)?;
    let open = drawn.shell.board.digest;
    let when = panel.digest.map(|d| vm::published_text(d, drawn.clock));
    let lines = [Some(tr("ui.board.digest")), when.map(SharedString::from)];
    let lines = lines.into_iter().flatten().collect();
    let button = icon_button_lines("board-digest", AppIcon::Digest, lines, IconBtnKind::Ghost)
        .aria_expanded(open)
        .when(open, |button| button.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(|this, _, _, cx| {
            this.board.digest = !this.board.digest;
            cx.notify();
        }));
    Some(button)
}

fn ask(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.call(
        window,
        cx,
        |client| client.request_digest(),
        |shell, (), window, cx| shell.reload_live(window, cx),
    );
}

/// `None`: folded.
pub(super) fn view(drawn: &Drawn, cx: &mut Context<Shell>) -> Option<Div> {
    let (view, panel) = concierge(drawn).filter(|_| drawn.shell.board.digest)?;
    let (now, zone) = (drawn.clock, TimeZone::system());
    let text = match panel.digest {
        Some(digest) => markdown("digest-text", digest.text.clone())
            .selectable(true)
            .text_size(theme::text_body())
            .on_link_click(story::open_link(cx.entity().downgrade()))
            .into_any_element(),
        None => muted(vm::none_text(view, now, &zone)).into_any_element(),
    };
    let when = panel.digest.map(|digest| {
        let lines = vm::published_tooltip(digest, now, &zone);
        let said = vm::published_text(digest, now);
        with_tooltip_lines(
            div()
                .id("digest-when")
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(said),
            lines.into_iter().map(SharedString::from).collect(),
        )
    });
    let failure = panel.failure.map(|failure| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::DANGER))
            .child(vm::failure_text(failure))
    });
    let running = panel.refresh == Refresh::Running;
    let lines: Vec<SharedString> = (vm::refresh_tooltip(panel.refresh).into_iter())
        .map(SharedString::from)
        .collect();
    let again = if running {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(ICON_BUTTON))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(spinner("digest-spinner"))
            .into_any_element()
    } else {
        let button = icon_button_lines("digest-again", AppIcon::Refresh, lines, IconBtnKind::Ghost);
        match panel.refresh == Refresh::Ready && drawn.cut.is_none() {
            true => button
                .on_click(cx.listener(|this, _, window, cx| ask(this, window, cx)))
                .into_any_element(),
            false => disabled(button).into_any_element(),
        }
    };
    let close = icon_button(
        "digest-close",
        AppIcon::Close,
        tr("ui.board.story.close"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.board.digest = false;
        cx.notify();
    }));
    Some(
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap_1p5()
            .mt_1()
            .pt_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.board.digest")),
            )
            .child(div().w_full().max_w(px(TEXT_MAX)).child(text))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(when)
                    .children(panel.digest.and_then(vm::author_text).map(meta))
                    .children(failure)
                    .child(again)
                    .child(close),
            ),
    )
}
