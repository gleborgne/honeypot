//! The log tab and its rows.

use std::time::Duration;

use gpui_kit::base::SelectableText;
use gpui_kit::component::input::Input;
use gpui_kit::*;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::layout::{self};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self, LogRow};

pub(super) fn log_tab(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let search = shell.cockpit.log_search.read(cx).value().to_string();
    shell.cockpit.log_filter.search = search;
    shell.cockpit.visible =
        viewmodel::filter_log(&shell.cockpit.entries, &shell.cockpit.log_filter);
    let state = &shell.cockpit;
    let count = state.visible.len();
    if state.follow {
        state.log_scroll.scroll_to_bottom();
    }
    let view = cx.entity();
    let list = uniform_list("log-rows", count, move |range, _, cx| {
        let cockpit = &view.read(cx).cockpit;
        range
            .filter_map(|ix| {
                cockpit
                    .visible
                    .get(ix)
                    .and_then(|&row| cockpit.rows.get(row))
                    .map(|row| log_row_element(ix, row))
            })
            .collect::<Vec<_>>()
    })
    .track_scroll(&state.log_scroll)
    .flex_1()
    .font_family(theme::mono())
    .text_size(theme::text_log())
    .text_color(c(theme::TEXT));

    let scroll = state.log_scroll.clone();
    let log_box = div()
        .id("log-box")
        .track_focus(&state.log_focus)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, window, cx| {
                this.cockpit.log_focus.focus(window, cx);
            }),
        )
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
            let dy = event.delta.pixel_delta(px(theme::ROW_HEIGHT)).y;
            if dy > px(0.) {
                this.cockpit.follow = false;
            } else if scroll.is_scrolled_to_end() == Some(true) {
                this.cockpit.follow = true;
            }
            layout::hold_page_scroll(&scroll, cx);
            cx.notify();
        }))
        .child(list);

    let follow = state.follow;
    let copied = state.copied;
    let filter = state.log_filter.clone();
    let total = state.entries.len();
    let lines = if count == total {
        trn("ui.log.lines", count)
    } else {
        trf(
            "ui.calm.log.shown",
            &[("n", count.to_string()), ("total", total.to_string())],
        )
    };
    let chip = |id: &'static str, key: &'static str, on: bool| choice(id, tr(key), on);
    let filters = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .child(
            chip("log-writes", "ui.calm.log.writes", filter.writes).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.writes = !this.cockpit.log_filter.writes;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-commands", "ui.calm.log.commands", filter.commands).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.commands = !this.cockpit.log_filter.commands;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-errors", "ui.calm.log.errors", filter.errors).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.errors = !this.cockpit.log_filter.errors;
                    cx.notify();
                },
            )),
        )
        .child(
            chip("log-reads", "ui.calm.log.show_reads", filter.show_reads).on_click(cx.listener(
                |this, _, _, cx| {
                    this.cockpit.log_filter.show_reads = !this.cockpit.log_filter.show_reads;
                    cx.notify();
                },
            )),
        );
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .child(filters)
                .child(
                    div()
                        .w(px(220.))
                        .child(Input::new(&shell.cockpit.log_search).prefix(icon_colored(
                            AppIcon::Search,
                            ICON_SMALL,
                            theme::TEXT_SUBTLE,
                        ))),
                )
                .child(muted(lines))
                .child(div().flex_1())
                .child(
                    button_with_icon(
                        "follow",
                        AppIcon::FollowLive,
                        if follow {
                            tr("ui.log.following")
                        } else {
                            tr("ui.log.back_to_live")
                        },
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cockpit.follow = true;
                        cx.notify();
                    })),
                )
                .child(
                    if copied {
                        icon_button(
                            "copy-all",
                            AppIcon::Check,
                            tr("ui.log.copied"),
                            IconBtnKind::Ghost,
                        )
                        .text_color(c(theme::SUCCESS))
                    } else {
                        icon_button(
                            "copy-all",
                            AppIcon::Copy,
                            tr("ui.log.copy_all"),
                            IconBtnKind::Ghost,
                        )
                    }
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The whole journal, not only the rows currently rendered.
                        let text = viewmodel::log_to_text(&this.cockpit.entries);
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        this.cockpit.copied = true;
                        cx.notify();
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(2)).await;
                            let _ = this.update(cx, |shell, cx| {
                                shell.cockpit.copied = false;
                                cx.notify();
                            });
                        })
                        .detach();
                    })),
                ),
        )
        .child(log_box)
}

fn log_row_element(ix: usize, row: &LogRow) -> Div {
    let mut highlights = vec![
        (
            row.time.clone(),
            HighlightStyle {
                color: Some(c(theme::PLACEHOLDER)),
                ..Default::default()
            },
        ),
        (
            row.kind.clone(),
            HighlightStyle {
                color: Some(c(row.kind_color)),
                ..Default::default()
            },
        ),
    ];
    if !row.agent.is_empty() {
        highlights.push((
            row.agent.clone(),
            HighlightStyle {
                color: Some(c(theme::TEXT_STRONG_MUTED)),
                ..Default::default()
            },
        ));
    }
    div()
        .h(px(theme::ROW_HEIGHT))
        .w_full()
        .px_4()
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(
            SelectableText::new(("log-line", ix), row.text.clone())
                .document_order(ix as u64)
                .highlights(highlights),
        )
}
