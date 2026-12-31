//! The bar at the bottom of the window (DESIGN.md "Status bar"): what is used of each
//! subscription, in one quiet line. The details show on hover, and open above the bar on a click.
//! The words and the numbers come from [`honeypot_view::gauge`].

use gpui_kit::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::Shell;
use crate::screens::accounts;
use crate::screens::gauge as drawn;
use crate::screens::points;
use honeypot_core::accounts::HarnessAccounts;
use honeypot_ui::components::*;
use honeypot_ui::harness_logo::harness_logo;
use honeypot_ui::i18n::tr;
use honeypot_ui::layers::{self, Shade};
use honeypot_ui::layout::{viewport_height, viewport_width};
use honeypot_ui::theme::{self, c};
use honeypot_view::gauge::{self, BarItem, Level};

const HEIGHT: f32 = 28.;
const DETAILS_WIDTH: f32 = 440.;

pub struct StatusBar {
    /// The details are open.
    open: bool,
    scroll: ScrollHandle,
}

impl StatusBar {
    pub fn new() -> Self {
        Self {
            open: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn close(&mut self) -> bool {
        std::mem::take(&mut self.open)
    }
}

fn refresh(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.call(
        window,
        cx,
        |client| client.refresh_accounts(),
        |this, view, _, _| this.store.accounts = view,
    );
}

/// "Refresh", or that the levels are being read.
pub fn refresh_button(shell: &Shell, id: &'static str, cx: &mut Context<Shell>) -> Stateful<Div> {
    if shell.store.accounts.refreshing {
        return icon_button_disabled(id, AppIcon::Refresh, tr("ui.gauge.refreshing"));
    }
    icon_button(
        id,
        AppIcon::Refresh,
        tr("ui.gauge.refresh"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, window, cx| refresh(this, window, cx)))
}

/// Always there, even while no harness says anything: what was just done with a point shows in it,
/// and the page must not move for that.
pub(super) fn render(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    // The window of a task does not follow the accounts: the main one shows them.
    let items = match shell.only {
        Some(_) => Vec::new(),
        None => gauge::bar_items(&shell.store.accounts, Timestamp::now(), &TimeZone::system()),
    };
    let items: Vec<_> = items.into_iter().map(|it| item(shell, it, cx)).collect();
    let refresh =
        (!items.is_empty()).then(|| refresh_button(shell, "gauge-refresh", cx).size(px(24.)));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(HEIGHT))
        .px_3()
        .bg(c(theme::SURFACE_SOFT))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .children(items)
        .children(refresh)
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .justify_end()
                .children(points::notice(shell, cx)),
        )
        .children(crate::screens::group_actions::status(shell, cx))
        .children(crate::screens::delete_task::status(shell, cx))
        .children(crate::screens::group_actions::cleanup::button_in_bar(
            shell, cx,
        ))
}

fn item(shell: &Shell, item: BarItem, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mark = match item.level {
        Level::High | Level::Full => Some(AppIcon::CircleAlert),
        _ if item.old => Some(AppIcon::Schedule),
        _ => None,
    };
    let color = drawn::color(item.level);
    let element = div()
        .id(SharedString::from(format!("gauge-{}", item.harness)))
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(px(22.))
        .px_2()
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .role(Role::Button)
        .aria_label(SharedString::from(item.label))
        .aria_expanded(shell.status_bar.open)
        .on_click(cx.listener(|this, _, _, cx| {
            this.status_bar.open = true;
            cx.notify();
        }))
        .child(harness_logo(item.harness, ICON))
        .child(
            div()
                .font_family(theme::mono())
                .text_color(c(color))
                .child(item.share),
        )
        .children(mark.map(|mark| icon_colored(mark, 12., color)));
    if shell.status_bar.open {
        // The details say it all: nothing over them.
        return focusable(element);
    }
    let lines = item.tip.into_iter().map(SharedString::from).collect();
    with_tooltip_lines(focusable(element), lines)
}

/// Every account and its windows, above the bar. A click beside it closes it.
pub(super) fn details(
    shell: &Shell,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    if !shell.status_bar.open {
        return None;
    }
    let view = &shell.store.accounts;
    let accounts = view.harnesses.iter().map(|h| harness(h, view.warn_from));
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.gauge.title")),
        )
        .child(refresh_button(shell, "gauge-details-refresh", cx))
        .child(
            icon_button(
                "gauge-details-settings",
                AppIcon::Tune,
                tr("ui.gauge.settings"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.status_bar.close();
                accounts::show(this, accounts::Tab::Agents, window, cx);
            })),
        )
        .child(
            dialog_close("gauge-details-close", true).on_click(cx.listener(|this, _, _, cx| {
                this.status_bar.close();
                cx.notify();
            })),
        );
    let panel = card()
        .id("gauge-details")
        .occlude()
        .absolute()
        .left_2()
        .bottom(px(HEIGHT + 6.))
        .w(px(DETAILS_WIDTH.min(viewport_width(window) - 16.)))
        .max_h(px(viewport_height(window) - HEIGHT - 80.))
        .p_4()
        .gap_3()
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
        .child(head)
        .child(
            div()
                .id("gauge-details-list")
                .track_scroll(&shell.status_bar.scroll)
                .flex()
                .flex_col()
                .flex_shrink_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_4()
                .children(accounts),
        );
    // A click beside the panel closes it.
    let beside = div()
        .id("gauge-details-beside")
        .absolute()
        .size_full()
        .on_click(cx.listener(|this, _, _, cx| {
            this.status_bar.close();
            cx.notify();
        }));
    let layer = layers::over("gauge-details-layer", Shade::None, |layer| {
        layer
            .aria_label(tr("ui.gauge.title"))
            .child(beside)
            .child(panel)
    });
    Some(layer)
}

fn harness(harness: &HarnessAccounts, warn_from: u8) -> Div {
    let accounts = harness.accounts.iter().map(|account| {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(theme::text_secondary())
                    .font_weight(FontWeight::MEDIUM)
                    .child(harness_logo(harness.harness, ICON))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(gauge::full_name(harness.harness, account)),
                    ),
            )
            .child(drawn::account_windows(account, warn_from))
    });
    div().flex().flex_col().gap_4().children(accounts)
}

/// `--screen gauge` (mock): the details open.
pub(crate) fn demo(shell: &mut Shell) {
    shell.status_bar.open = true;
}
