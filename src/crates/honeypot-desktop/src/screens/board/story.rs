//! "What happened?": the text of the concierge, or why there is none, unfolded in the band.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::{Drawn, meta};
use crate::app::Shell;
use crate::screens::concierge::request_digest;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{shared, tr, trf};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::at_words;
use honeypot_view::concierge as vm;

/// The longest line that is still easy to read.
const TEXT_MAX: f32 = 900.;

pub(super) struct Story<'a> {
    panel: vm::Panel<'a>,
    view: &'a honeypot_client::concierge::ConciergeView,
}

/// `None` when the concierge is off, or when nobody can ask it anything.
pub(super) fn of<'a>(drawn: &Drawn<'a>) -> Option<Story<'a>> {
    let view = (drawn.shell.store.concierge.as_ref()).filter(|_| drawn.cut.is_none())?;
    let panel = vm::panel(view)?;
    Some(Story { panel, view })
}

pub(super) fn view(drawn: &Drawn, story: Story, cx: &mut Context<Shell>) -> Div {
    let Story { panel, view } = story;
    let now = drawn.clock;
    let tz = jiff::tz::TimeZone::system();
    let writing = panel.refresh == vm::Refresh::Running;
    let text = match panel.digest {
        Some(digest) => {
            let tasks = drawn.shell.store.tasks.iter();
            let known = tasks.map(|task| task.id.clone()).collect();
            markdown("digest-text", digest.text.clone())
                .selectable(true)
                .text_size(theme::text_body())
                .on_link_click(open_link(cx.entity().downgrade(), known))
                .into_any_element()
        }
        None if writing => muted(tr("ui.concierge.running_line")).into_any_element(),
        None => muted(vm::none_text(view, now, &tz)).into_any_element(),
    };
    let failure = panel.failure.map(|failure| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(AppIcon::CircleAlert, ICON_SMALL))
            .child(vm::failure_text(failure))
    });
    let author = panel.digest.map(|digest| {
        let when = at_words(digest.published_at, now);
        with_tooltip_lines(
            meta(trf("ui.board.story.by", &[("when", when)])).id("digest-published"),
            shared(vm::published_tooltip(digest, now, &tz)),
        )
    });
    let close = icon_button(
        "story-close",
        AppIcon::Close,
        tr("ui.board.story.close"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.board.story = false;
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(TEXT_MAX))
        .gap_1p5()
        .mt_1()
        .pt_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(text)
        .children(failure)
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .children(author)
                .child(again(panel.refresh, cx))
                .child(close),
        )
}

/// Asks for the text again: a spinner while it is written, faded with the reason when it cannot be.
fn again(refresh: vm::Refresh, cx: &mut Context<Shell>) -> AnyElement {
    let tip = shared(vm::refresh_tooltip(refresh));
    match refresh {
        vm::Refresh::Ready => icon_button(
            "digest-refresh",
            AppIcon::Refresh,
            tr("ui.board.story.again"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, window, cx| request_digest(shell, window, cx)))
        .into_any_element(),
        vm::Refresh::Running => with_tooltip_lines(
            div()
                .id("digest-refresh")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(ICON_BUTTON))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(spinner("concierge-spinner")),
            tip,
        )
        .into_any_element(),
        _ => disabled(icon_button_lines(
            "digest-refresh",
            AppIcon::Refresh,
            tip,
            IconBtnKind::Ghost,
        ))
        .into_any_element(),
    }
}

/// The task a link of the text opens: only tasks the Board knows (a closed task is not a link).
/// The project of the link is not compared: the links of a task change after the text is written.
fn open_link(
    weak: WeakEntity<Shell>,
    known: Vec<TaskId>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    move |url, _, window, cx| {
        if let Some(task) = vm::parse_task_link(url).map(TaskId::from) {
            if known.contains(&task) {
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |shell, cx| shell.open_task(&task, window, cx));
                });
            }
        } else if url.starts_with("https://") || url.starts_with("http://") {
            let _ = crate::opener::open_url(url);
        }
    }
}
