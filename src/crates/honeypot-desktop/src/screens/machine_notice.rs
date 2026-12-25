//! What the screens show of the machine a task is on: its badge, and what says that it does not
//! answer: a band, the look of a card, the end of a conversation.

use gpui_kit::*;
use honeypot_core::TaskId;
use jiff::Timestamp;

use crate::app::Shell;
use crate::store::{Away, Store};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::machines::{self, Look};
use honeypot_view::viewmodel::local_clock;

/// The name of the machine of this task. `None` for a task of this computer: most are, and saying
/// it everywhere would hide the others.
pub fn badge(store: &Store, task: &TaskId) -> Option<Stateful<Div>> {
    store
        .place(task)
        .map(|away| of(away, SharedString::from(format!("machine-of-{task}"))))
}

/// The same in a narrow list: it gives way to the project, and says when its machine was last heard.
pub fn dated_badge(store: &Store, task: &TaskId) -> Option<Stateful<Div>> {
    let away = store.place(task)?;
    let heard = heard(away).map(|time| meta(time).flex_none());
    let id = SharedString::from(format!("machine-of-{task}"));
    Some(of(away, id).flex_shrink_1().min_w_0().children(heard))
}

/// Only its icon, on a line with no room for a name.
pub fn sign(store: &Store, task: &TaskId) -> Option<Div> {
    let away = store.place(task)?;
    let glyph = icon_colored(glyph(away), 13., theme::TEXT_SUBTLE);
    Some(div().flex_none().child(glyph))
}

fn glyph(away: &Away) -> AppIcon {
    if machines::look(&away.view) == Look::Silent {
        AppIcon::Unplug
    } else {
        AppIcon::Server
    }
}

/// When it was last heard, once it does not answer.
fn heard(away: &Away) -> Option<String> {
    let at = away.view.heard.filter(|_| !away.is_ready())?;
    Some(local_clock(at))
}

fn meta(text: impl Into<SharedString>) -> Div {
    div()
        .whitespace_nowrap()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The card of a task whose machine does not answer: pale, with a broken line around.
pub fn stale<E: Styled>(card: E) -> E {
    card.bg(c(theme::SURFACE_SOFT))
        .border_dashed()
        .border_color(c(theme::BORDER_STRONG))
}

/// "Last news at 14:06", in place of what the agent does.
pub fn last_news(away: &Away) -> Option<Div> {
    let text = machines::last_news(&away.view)?;
    Some(
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(AppIcon::Clock, ICON_SMALL))
            .child(text),
    )
}

/// The machine of the open task; `None`: this computer.
pub fn open_place(shell: &Shell) -> Option<&Away> {
    shell.store.machine(&shell.open_machine()?)
}

/// The machine of the open task does not answer: nothing can be asked of it.
pub fn open_is_silent(shell: &Shell) -> bool {
    open_place(shell).is_some_and(|away| !away.is_ready())
}

fn open_heard(shell: &Shell, key: &str) -> Option<SharedString> {
    let time = heard(open_place(shell)?)?;
    Some(trf(key, &[("time", time)]))
}

/// "Seen at 14:06", beside where the open task stands.
pub fn seen_at(shell: &Shell) -> Option<Div> {
    open_heard(shell, "ui.machines.thread.seen_at").map(meta)
}

/// "State read at 14:06", above its branches.
pub fn read_at(shell: &Shell) -> Option<Div> {
    open_heard(shell, "ui.machines.thread.read_at").map(meta)
}

/// The end of its conversation: nothing came since.
pub fn nothing_since(shell: &Shell) -> Option<Div> {
    let text = open_heard(shell, "ui.machines.thread.nothing_since")?;
    let rule = || {
        div()
            .flex_1()
            .h(px(1.))
            .border_t_1()
            .border_dashed()
            .border_color(c(theme::BORDER_STRONG))
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(rule())
            .child(meta(text))
            .child(rule()),
    )
}

/// The same for a machine known already.
pub fn of(away: &Away, id: SharedString) -> Stateful<Div> {
    let name = away.name().to_owned();
    let mut tip = vec![trf("ui.machines.badge", &[("name", name.clone())])];
    tip.extend(machines::why_not(&away.view, Timestamp::now()).map(SharedString::from));
    let chip = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .h(px(24.))
        .max_w(px(180.))
        .px_2()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(icon(glyph(away), 13.))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme::mono())
                .child(name),
        );
    with_tooltip_lines(chip, tip)
}

/// "atelier no longer answers", what it means, and "Try again".
pub fn band(
    line: SharedString,
    more: Vec<SharedString>,
    away: &Away,
    id: &'static str,
    cx: &mut Context<Shell>,
) -> Div {
    let words = div()
        .flex()
        .flex_col()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(line))
        .children(more.into_iter().map(muted));
    strip(words, away, id, cx).rounded(theme::radius())
}

/// Words between the sign of a cut and "Try again".
fn strip(words: Div, away: &Away, id: &'static str, cx: &mut Context<Shell>) -> Div {
    let machine = away.id().clone();
    let retry = button_with_icon(
        SharedString::from(format!("{id}-{machine}")),
        AppIcon::Refresh,
        tr("ui.machines.retry"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        if let Some(away) = shell.store.machine(&machine) {
            away.machine.link.try_again();
        }
        cx.notify();
    }));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_4()
        .py(px(10.))
        .bg(c(theme::SURFACE_MUTED))
        .text_size(theme::text_secondary())
        .child(icon(AppIcon::Unplug, ICON))
        .child(words.flex_1().min_w_0())
        .child(retry)
}

/// Above the board: one band for each machine out of reach.
pub fn board_bands(shell: &Shell, cx: &mut Context<Shell>) -> Vec<Div> {
    let now = Timestamp::now();
    let mut bands = Vec::new();
    for away in &shell.store.away {
        let Some(line) = machines::trouble_line(away.name(), &away.view, now) else {
            continue;
        };
        let shown = machines::shown_as_of(&away.view, away.side.open_tasks());
        let words = match shown {
            Some(shown) => format!("{line}. {shown}"),
            None => line,
        };
        let words = div().child(words);
        bands.push(strip(words, away, "board-retry", cx).rounded(theme::radius()));
    }
    bands
}

/// Above the thread of a task whose machine does not answer.
pub fn thread_band(shell: &Shell, task: &TaskId, cx: &mut Context<Shell>) -> Option<Div> {
    let away = shell.store.silent_place(task)?;
    let line = machines::trouble_line(away.name(), &away.view, Timestamp::now())?;
    let mut more = Vec::new();
    if machines::look(&away.view) == Look::Silent {
        more.push(tr("ui.machines.thread.goes_on").to_string());
    }
    more.extend(machines::next_look(&away.view));
    let words = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_x_3()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(line))
        .child(muted(more.join(" ")).min_w_0());
    let band = strip(words, away, "thread-retry", cx);
    Some(band.border_b_1().border_color(c(theme::BORDER)))
}
