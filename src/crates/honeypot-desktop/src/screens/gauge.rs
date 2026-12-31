//! What is left of the subscriptions, drawn: the windows of an account, the notice of the Board
//! and the lines of a launch (spec §14 "Subscription gauge"). The words and the rules are in
//! [`honeypot_view::gauge`].

use gpui_kit::*;
use honeypot_core::accounts::{AccountView, AccountsView};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::app::Shell;
use crate::screens::accounts::{Tab, show};
use honeypot_client::LaunchPreview;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::gauge::{self, Level, Warning, WindowRow};

/// A level is gray: only a real problem has a color, and a high level has a sign of its own.
pub fn color(level: Level) -> theme::Color {
    match level {
        Level::Unknown | Level::Calm => theme::TEXT_SUBTLE,
        Level::High => theme::TEXT,
        Level::Full => theme::DANGER,
    }
}

/// The windows of an account, one line each, then why something is missing.
pub fn account_windows(account: &AccountView, warn_from: u8) -> Div {
    let now = Timestamp::now();
    let rows = gauge::rows(account, warn_from, now, &TimeZone::system());
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(theme::text_secondary())
        .children(rows.into_iter().map(window_row))
        .children(gauge::note(account, now).map(muted))
}

fn window_row(row: WindowRow) -> Div {
    let color = color(row.level);
    let share = div()
        .flex_none()
        .w(px(68.))
        .text_right()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(color))
        .child(row.share);
    let bar = match row.used {
        Some(used) => progress_bar(f32::from(used) / 100., color),
        // Not an empty bar: that would say that all is left.
        None => div().h(px(1.)).bg(c(theme::BORDER)),
    };
    let mut when: Vec<String> = vec![row.reset, row.read];
    when.retain(|text| !text.is_empty());
    let when = div()
        .flex()
        .items_center()
        .gap_1()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .children((row.old).then(|| icon(AppIcon::Schedule, 12.)))
        .child(div().min_w_0().child(when.join(" · ")));
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                // Gives up its room first when the window is narrow.
                .child(div().w(px(150.)).min_w(px(48.)).child(row.name))
                .child(div().flex_1().min_w(px(40.)).child(bar))
                .child(share),
        )
        .child(when)
}

fn sign(level: Level) -> impl IntoElement {
    let color = match level {
        Level::Full => theme::DANGER,
        _ => theme::TEXT_SUBTLE,
    };
    icon_colored(AppIcon::CircleAlert, ICON_SMALL, color)
}

/// Under the title of the Board: the accounts close to a limit, until the person closes them.
pub fn board_notice(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let view = &shell.store.accounts;
    let (now, tz) = (Timestamp::now(), TimeZone::system());
    if gauge::board_warnings(view, &[], &[], now, &tz).is_empty() {
        return None;
    }
    let client = &shell.store.client;
    let agents = client.agents(None).unwrap_or_default();
    let recipes = client.orchestrations().unwrap_or_default();
    let warnings = gauge::board_warnings(view, &agents, &recipes, now, &tz);
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pl_4()
            .pr(px(14.))
            .py(px(5.))
            .rounded(theme::radius_section())
            .bg(c(theme::SURFACE_SOFT))
            .border_1()
            .border_color(c(theme::BORDER))
            .text_size(theme::text_secondary())
            .children(warnings.into_iter().map(|warning| notice(warning, cx))),
    )
}

fn notice(warning: Warning, cx: &mut Context<Shell>) -> Div {
    let id = |part: &str| SharedString::from(format!("gauge-notice-{part}-{}", warning.quota));
    let see = icon_button(
        id("see"),
        AppIcon::Accounts,
        tr("ui.gauge.warning.details"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, window, cx| show(this, Tab::Agents, window, cx)));
    let close = icon_button(
        id("close"),
        AppIcon::Close,
        tr("ui.gauge.warning.close"),
        IconBtnKind::Ghost,
    );
    let (quota, periods) = (warning.quota.clone(), warning.periods.clone());
    let close = close.on_click(cx.listener(move |this, _, window, cx| {
        let (quota, periods) = (quota.clone(), periods.clone());
        this.call(
            window,
            cx,
            move |client| client.close_limit_warnings(&quota, &periods),
            |this, view, _, _| this.store.accounts = view,
        );
    }));
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(sign(warning.level))
        .child(short_words(&warning))
        .child(see)
        .child(close)
}

/// One line on the Board: the tasks are what the page is for. What it touches is in the tooltip.
fn short_words(warning: &Warning) -> Stateful<Div> {
    let words = div()
        .id(SharedString::from(format!("gauge-words-{}", warning.quota)))
        .flex_1()
        .min_w_0()
        .truncate()
        .child(warning.text.clone());
    let mut lines: Vec<SharedString> = vec![warning.text.clone().into()];
    if !warning.concerns.is_empty() {
        lines.push(warning.concerns.clone().into());
    }
    with_tooltip_lines(words, lines)
}

fn words(warning: &Warning) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(warning.text.clone())
        .children(
            (!warning.concerns.is_empty())
                .then(|| muted(warning.concerns.clone()).text_size(theme::text_meta())),
        )
}

/// Plans the launch of a form at the local time given.
pub type Later = fn(&mut Shell, &str, &mut Window, &mut Context<Shell>);

/// The accounts a launch is about to use, when little is left of them. `later` starts it once the
/// limit is over, for a form that can.
pub fn launch_lines(
    accounts: &AccountsView,
    preview: &LaunchPreview,
    later: Option<Later>,
    cx: &mut Context<Shell>,
) -> Vec<Div> {
    let (now, tz) = (Timestamp::now(), TimeZone::system());
    let warnings = gauge::launch_warnings(accounts, &preview.quotas, now, &tz);
    // One start for all of them: once the last limit is over.
    let over: Option<Vec<Timestamp>> = warnings.iter().map(|w| w.over_at).collect();
    let over = over.and_then(|all| all.into_iter().max());
    let mut lines: Vec<Div> = warnings
        .iter()
        .map(|warning| {
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().pt(px(3.)).child(sign(warning.level)))
                .child(words(warning))
        })
        .collect();
    if let (Some(later), Some(over), Some(last)) = (later, over, lines.pop()) {
        let at = gauge::after(over, &tz);
        let when = honeypot_view::viewmodel::relative_when(over, now, &tz);
        let start = button_with_icon(
            "gauge-launch-later",
            AppIcon::Schedule,
            tr("ui.gauge.warning.launch_after"),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| later(this, &at, window, cx)));
        let tip = honeypot_ui::i18n::trf("ui.gauge.warning.launch_after_tip", &[("when", when)]);
        lines.push(last.child(with_tooltip(start, tip).flex_none()));
    }
    lines
}
