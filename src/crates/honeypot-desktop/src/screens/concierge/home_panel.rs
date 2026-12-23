//! The panel of the Board: the digest, or why there is none.

use gpui_kit::*;
use honeypot_core::TaskId;
use jiff::Timestamp;

use super::requests::request_digest;
use crate::app::Shell;
use crate::screens::board::Ruler;
use honeypot_client::concierge::ConciergeView;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{shared, tr};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::concierge as vm;

/// The task a digest link opens: only tasks the Board knows (a closed task is not a link). The
/// project of the link is not compared: the links of a task change after the digest is written.
fn open_digest_link(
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

/// The panel above the Board's calculated summary: the digest, or why there is none. `None`
/// when the concierge shows nothing (off, no agent, not on this service). `folded`: only the
/// line that dates the digest; `ruler` measures its text.
pub fn home_panel(
    shell: &Shell,
    view: &ConciergeView,
    folded: bool,
    ruler: &Ruler,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let panel = vm::panel(view)?;
    let now = Timestamp::now();
    let tz = jiff::tz::TimeZone::system();

    let mut head = div().flex().items_center().gap_2().child(icon_colored(
        AppIcon::Concierge,
        ICON,
        theme::TEXT_SUBTLE,
    ));
    head = head.child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.concierge.title")),
    );
    if let Some(digest) = panel.digest {
        head = head.child(with_tooltip_lines(
            div()
                .id("digest-published")
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(vm::published_text(digest, now)),
            shared(vm::published_tooltip(digest, now, &tz)),
        ));
        if let Some(author) = vm::author_text(digest) {
            head = head.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(author),
            );
        }
    }
    head = head.child(div().flex_1());

    // Refresh: a spinner while the digest is written, grey with the reason when unusable.
    let tooltip = shared(vm::refresh_tooltip(panel.refresh));
    head = head.child(match panel.refresh {
        vm::Refresh::Ready => icon_button_lines(
            "digest-refresh",
            AppIcon::Refresh,
            tooltip,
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
            tooltip,
        )
        .into_any_element(),
        _ => icon_button_lines(
            "digest-refresh",
            AppIcon::Refresh,
            tooltip,
            IconBtnKind::Ghost,
        )
        .opacity(0.45)
        .cursor_default()
        .into_any_element(),
    });
    if let Some(digest) = panel.digest {
        let key = digest.published_at.to_string();
        head = head.child(
            icon_button(
                "digest-fold",
                if folded {
                    AppIcon::ChevronDown
                } else {
                    AppIcon::ChevronUp
                },
                tr(if folded {
                    "ui.concierge.expand"
                } else {
                    "ui.concierge.collapse"
                }),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::prefs::set_digest_folded(&key, !folded);
                cx.notify();
            })),
        );
    }

    let mut body = div().relative().flex().flex_col().gap_2();
    // Folded, the text is only measured: the panel keeps the height of its first line.
    if folded && panel.digest.is_some() && panel.failure.is_none() {
        body = body.absolute().left_4().right_4();
    }
    match panel.digest {
        Some(digest) => {
            let known = shell.store.tasks.iter().map(|t| t.id.clone()).collect();
            let text = markdown("digest-text", digest.text.clone())
                .selectable(true)
                .text_size(px(theme::TEXT_BODY))
                .on_link_click(open_digest_link(cx.entity().downgrade(), known));
            body = body.child(ruler.digest(text, folded));
        }
        None if panel.refresh == vm::Refresh::Running => {
            body = body.child(muted(tr("ui.concierge.running_line")));
        }
        None => body = body.child(muted(vm::none_text(view, now, &tz))),
    }
    if let Some(failure) = panel.failure {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(vm::failure_text(failure)),
        );
    }
    Some(
        card()
            .relative()
            .id("digest-panel")
            .px_4()
            .py_3()
            .gap_2()
            .child(head)
            .child(body)
            .into_any_element(),
    )
}
