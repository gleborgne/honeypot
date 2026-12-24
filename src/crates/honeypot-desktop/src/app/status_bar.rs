//! The bar at the bottom of the window (DESIGN.md "Status bar"): what is used of each
//! subscription, in one quiet line. The details show on hover, and open above the bar on a click.
//! The words and the numbers come from [`honeypot_view::gauge`].

use gpui_kit::*;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::{Route, Shell};
use crate::screens::gauge as drawn;
use honeypot_core::accounts::HarnessAccounts;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layout::{viewport_height, viewport_width};
use honeypot_ui::theme::{self, c};
use honeypot_view::gauge::{self, BarItem, Level};

const HEIGHT: f32 = 28.;
const DETAILS_WIDTH: f32 = 440.;

pub struct StatusBar {
    /// The details are open.
    open: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// What had the keyboard before the details.
    back: Option<WeakFocusHandle>,
    restore: bool,
}

impl StatusBar {
    pub fn new(cx: &mut App) -> Self {
        Self {
            open: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            back: None,
            restore: false,
        }
    }

    pub fn close(&mut self) -> bool {
        let was = std::mem::take(&mut self.open);
        self.restore |= was;
        was
    }
}

/// The keyboard goes back where it was once the details are closed.
pub(super) fn restore_focus(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if std::mem::take(&mut shell.status_bar.restore) {
        let back = shell.status_bar.back.take().and_then(|h| h.upgrade());
        shell.take_focus(back, window, cx);
    }
}

pub fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.status_bar;
    st.back = window.focused(cx).map(|h| h.downgrade());
    st.restore = false;
    st.open = true;
    st.focus.focus(window, cx);
    cx.notify();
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

/// Nothing while no harness says anything: an empty bar would only take room.
pub(super) fn render(shell: &Shell, window: &Window, cx: &mut Context<Shell>) -> Option<Div> {
    let view = &shell.store.accounts;
    let items = gauge::bar_items(view, Timestamp::now(), &TimeZone::system());
    if items.is_empty() {
        return None;
    }
    let names = gauge::bar_shows_names(viewport_width(window));
    let items: Vec<_> = items
        .into_iter()
        .map(|it| item(shell, it, names, cx))
        .collect();
    Some(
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
            .children(names.then(|| div().flex_none().pr_1().child(tr("ui.gauge.bar.used"))))
            .children(items)
            .child(refresh_button(shell, "gauge-refresh", cx).size(px(24.))),
    )
}

fn item(shell: &Shell, item: BarItem, names: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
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
        .on_click(cx.listener(|this, _, window, cx| open(this, window, cx)))
        .child(icon(item.icon, ICON_SMALL))
        .children(names.then(|| div().max_w(px(180.)).truncate().child(item.name)))
        .child(
            div()
                .font_family(theme::mono())
                .text_color(c(color))
                .child(item.share),
        )
        .children(mark.map(|mark| icon_colored(mark, 12., color)));
    let lines = item.tip.into_iter().map(SharedString::from).collect();
    with_tooltip_lines(focusable(element), lines)
}

/// Every account and its windows, above the bar. A click beside it closes it.
pub(super) fn details(
    shell: &Shell,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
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
                this.go(Route::Accounts, window, cx);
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
        .track_focus(&shell.status_bar.focus)
        .role(Role::Dialog)
        .aria_label(tr("ui.gauge.title"))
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
    Some(
        div()
            .id("gauge-details-scrim")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.status_bar.close();
                cx.notify();
            }))
            .child(panel.on_click(|_, _, cx| cx.stop_propagation())),
    )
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
                    .child(icon(gauge::harness_icon(harness.harness), ICON_SMALL))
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
