//! One task in the column of the tasks. The more it needs the human, the more room it takes: a
//! card while it is in progress or open, one line once it waits for something else or is finished.
//! A card says where the task stands in one sentence, with the words of the Board.

use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::head_bar;
use super::task_ring::ring;
use crate::app::Shell;
use crate::screens::task_tip::with_task_tip;
use crate::screens::{cut_notice, decisions, machine_notice, row_actions};
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{
    ChipKind, Group, HeadTone, Mood, Row, Scene, chips, is_held_by_you, measure, moment, sentence,
};
use honeypot_view::request_summary::tooltip_lines;
use honeypot_view::task_mark::{CardMark, card_mark, mark, waiting_hint};
use honeypot_view::viewmodel::Choice;

/// Height of a task shown on one line.
const LINE: f32 = 32.;
/// The dot of a card.
const DOT: f32 = 8.;
/// Between the border and the text.
const SIDE: f32 = 12.;

pub(super) fn task_item(
    shell: &Shell,
    row: &Row,
    scene: &Scene<'_>,
    selected: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let item = match row.group {
        Group::YourTurn | Group::Moving | Group::Later => card(shell, row, scene, selected, cx),
        // Put away: open or not, it asks for no attention.
        Group::Closed | Group::Snoozed => line(shell, row, selected, cx),
        // The open one says where it stands.
        _ if selected => card(shell, row, scene, selected, cx),
        Group::Pinned | Group::Waiting | Group::Finished => line(shell, row, false, cx),
    };
    with_task_tip(item, row, shell, cx)
}

/// What a card and a line share: a click opens the task.
fn base(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    focusable(
        div()
            .id(format!("task-{}", row.task.id))
            .flex()
            .flex_none()
            .px(px(SIDE))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
}

fn is_stale(shell: &Shell, row: &Row) -> bool {
    let moves = matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting);
    moves && shell.store.silent_place(&row.task.id).is_some()
}

/// Its machine does not answer: nobody knows whether the agent still works.
fn silent_sign() -> Icon {
    icon_colored(AppIcon::Unplug, ICON_SMALL, theme::TEXT_SUBTLE)
}

// ---------------------------------------------------------------- a card

/// The colours of a card.
struct Look {
    back: theme::Color,
    border: theme::Color,
    text: theme::Color,
    /// The count and the time.
    quiet: theme::Color,
    /// Behind everything there is a strong colour: red or blue words would not be read.
    strong: bool,
}

/// The open task has the colour of its head. The others stay pale: yellow for the ones that wait
/// for the human, red for one that goes in circles.
fn look(row: &Row, open: Option<HeadTone>, circles: bool) -> Look {
    let look = |back, border, quiet| Look {
        back,
        border,
        text: theme::TEXT,
        quiet,
        strong: false,
    };
    match (open, row.group) {
        (Some(HeadTone::Yours), _) => Look {
            back: theme::HONEY,
            border: theme::ON_ACCENT,
            text: theme::ON_ACCENT,
            quiet: theme::ON_ACCENT_MUTED,
            strong: true,
        },
        (Some(HeadTone::Going), _) => Look {
            back: theme::GOING,
            border: theme::GOING,
            text: theme::ON_GOING,
            quiet: theme::ON_GOING_MUTED,
            strong: true,
        },
        (Some(HeadTone::Quiet), _) => look(theme::SURFACE, theme::TEXT, theme::TEXT_SUBTLE),
        (None, Group::YourTurn) => look(
            theme::YOUR_TURN_BG,
            theme::YOUR_TURN_BORDER,
            theme::TEXT_STRONG_MUTED,
        ),
        (None, _) if circles => look(
            theme::DANGER_BG,
            theme::DANGER_BORDER,
            theme::TEXT_STRONG_MUTED,
        ),
        (None, _) => look(theme::SURFACE, theme::BORDER, theme::TEXT_SUBTLE),
    }
}

fn card(
    shell: &Shell,
    row: &Row,
    scene: &Scene<'_>,
    selected: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let yours = row.group == Group::YourTurn;
    let over = row.group == Group::Finished;
    // A draft has no step yet, a finished task has them all.
    let ringed = !over && row.group != Group::Later;
    let stale = is_stale(shell, row);
    // This computer does not answer: the last state stays, paler.
    let cut = shell.store.cut_for(&row.task.id).is_some();
    let circles = row.group == Group::Moving && scene.goes_in_circles(&row.task);
    let look = look(row, selected.then(|| head_bar::tone(shell, row)), circles);
    let meta = |text: SharedString| meta_text(text).text_color(c(look.quiet));
    let say = sentence(row, scene);
    let to_decide = chips(row, scene, say.kind)
        .into_iter()
        .find(|chip| chip.kind == ChipKind::ToDecide)
        .map(|chip| to_decide(chip.text));
    // The request is the sentence of the card; the others only count.
    let others = row.others_to_decide();
    let others = (others > 0 && is_held_by_you(row)).then(|| meta(trn("ui.board.more", others)));
    let moment = selected.then(|| moment(row, scene)).flatten();
    // A finished task says when; its page says the rest.
    let (said, moment) = match moment {
        Some(moment) if over => (moment, None),
        moment => (say.short, moment),
    };
    let color = match say.mood {
        _ if look.strong => look.text,
        _ if stale || row.group == Group::Later => theme::TEXT_SUBTLE,
        Mood::Alert => theme::DANGER,
        _ => theme::TEXT,
    };
    let group = SharedString::from(format!("task-card-{}", row.task.id));
    let (icons, _) = row_actions::hover_icons(shell, row, &group, cx);
    let title = div()
        .relative()
        .flex()
        .items_center()
        .gap_2()
        .children(card_sign(row, scene, stale, cut, ringed).filter(|_| !look.strong))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(row.task.title.clone()),
        )
        // Over the end of the title, under the pointer only.
        .child(
            icons
                .absolute()
                .top(px(-4.))
                .right(px(-6.))
                .rounded(theme::radius_small())
                .text_color(c(theme::TEXT))
                .group_hover(group.clone(), |s| s.bg(c(theme::SURFACE))),
        );
    // What waits for the human stays short: its page counts.
    let count = (!yours && !over).then(|| measure(row)).flatten();
    let count = count.map(|measure| meta(measure.short.into()).truncate());
    let counted = (count.is_some() || to_decide.is_some()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_2()
            .gap_y_1()
            .children(count)
            .children(to_decide)
    });
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(6.))
        .child(title)
        .child(
            div()
                .line_clamp(2)
                .text_ellipsis()
                .text_size(theme::text_secondary())
                .text_color(c(color))
                .child(said),
        )
        .children(moment.map(|text| meta(text.into())))
        .children(counted)
        .children(
            (yours && !stale)
                .then(|| permission_actions(row, cut, cx))
                .flatten(),
        )
        .children(others)
        .children(
            machine_notice::dated_badge(&shell.store, &row.task.id)
                .map(|badge| div().flex().child(badge)),
        );
    // Honey on honey would not be seen.
    let open_ink = (look.strong && yours).then_some(theme::ON_ACCENT);
    let item = base(row, cx)
        .text_color(c(look.text))
        .group(group)
        .gap(px(10.))
        .py(px(10.))
        .children(ringed.then(|| ring(row, circles, stale || cut, open_ink, "card")))
        .child(words);
    // A draft has no card until it is open.
    if row.group == Group::Later && !selected {
        return item
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)));
    }
    let item = item.bg(c(look.back)).border_color(c(look.border));
    if selected && yours && look.strong {
        return item.shadow(theme::outline(theme::ON_ACCENT, 1.));
    }
    let under_pointer = c(theme::BORDER_STRONG);
    item.when(!selected, |item| {
        item.hover(move |s| s.border_color(under_pointer))
    })
}

/// A dot, or an icon when the state is worth a shape. The ring has the colour of the dot, and
/// takes its place.
fn card_sign(row: &Row, scene: &Scene<'_>, stale: bool, cut: bool, ringed: bool) -> Option<Div> {
    let place = div().flex().flex_none().items_center();
    if stale {
        return Some(place.child(silent_sign()));
    }
    Some(match card_mark(row, scene) {
        CardMark::Dot(_) if ringed => return None,
        CardMark::Dot(color) => place.child(
            div()
                .size(px(DOT))
                .rounded_full()
                .bg(c(color))
                .when(cut, |dot| dot.opacity(FADED)),
        ),
        CardMark::Icon(name, color) => place.child(icon_colored(name, ICON, color)),
    })
}

/// "1 to decide": asked by an agent that goes on.
fn to_decide(text: String) -> Div {
    div()
        .flex_none()
        .px_2()
        .rounded_full()
        .bg(c(theme::HONEY))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::ON_ACCENT))
        .child(text)
}

fn meta_text(text: SharedString) -> Div {
    div()
        .whitespace_nowrap()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text)
}

/// The longest command a tooltip shows.
const TIP_LINES: usize = 12;
const TIP_WIDTH: usize = 110;

/// "Allow" and "Deny" under a permission request: the agent goes on without opening the task. The
/// tooltip of "Allow" holds the exact command.
fn permission_actions(row: &Row, cut: bool, cx: &mut Context<Shell>) -> Option<Div> {
    let decision = row.decision.as_ref()?;
    let DecisionBody::Permission { command, .. } = &decision.body else {
        return None;
    };
    let mut tip = vec![tr("ui.board.ask.allow_tip")];
    tip.extend(
        tooltip_lines(command, TIP_WIDTH, TIP_LINES)
            .into_iter()
            .map(SharedString::from),
    );
    let act = |name: &str,
               label: SharedString,
               kind: BtnKind,
               choice: Choice,
               cx: &mut Context<Shell>| {
        let decision: Decision = decision.clone();
        let id = format!("list-{name}-{}", row.task.id);
        let main = kind == BtnKind::Primary;
        let button = low(button(id, label, kind));
        let answer = move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            decisions::run_choice(this, &decision, choice, window, cx);
        };
        if main {
            cut_notice::writing_main(button, cut, cx, answer)
        } else {
            cut_notice::writing(button, cut, cx, answer)
        }
    };
    let allow = act(
        "allow",
        tr("ui.board.act.allow"),
        BtnKind::Primary,
        Choice::AllowOnce,
        cx,
    );
    // Without the service, its tooltip says why it does nothing.
    let allow = if cut {
        allow
    } else {
        with_tooltip_lines(allow, tip)
    };
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(allow)
            .child(act(
                "deny",
                tr("ui.board.act.deny"),
                BtnKind::Secondary,
                Choice::Deny,
                cx,
            )),
    )
}

// ---------------------------------------------------------------- one line

/// One line: the action icons take the place of the time while the pointer is on it. The card
/// beside it says what the line leaves out. `selected`: only a quiet background says so.
fn line(shell: &Shell, row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let waiting = row.group == Group::Waiting;
    let group = SharedString::from(format!("task-line-{}", row.task.id));
    let end: SharedString = if waiting {
        waiting_hint(row).into()
    } else {
        row.when.clone().into()
    };
    let (icons, count) = row_actions::hover_icons(shell, row, &group, cx);
    let sign = if is_stale(shell, row) {
        silent_sign()
    } else {
        let mark = mark(row);
        icon_colored(mark.icon, ICON, mark.color)
    };
    base(row, cx)
        .group(group.clone())
        .items_center()
        .gap_2()
        .h(px(LINE))
        // Closer to each other than the cards.
        .my(px(-2.))
        .border_color(gpui_kit::transparent_black())
        .text_size(theme::text_secondary())
        .text_color(c(if waiting || selected {
            theme::TEXT
        } else {
            theme::TEXT_SUBTLE
        }))
        .when(selected, |line| line.bg(c(theme::SURFACE_MUTED)))
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
        .child(div().flex().flex_none().child(sign))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(row.task.title.clone()),
        )
        .children(machine_notice::sign(&shell.store, &row.task.id))
        .child(
            div()
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .justify_end()
                .h_full()
                // Room for the icons, which are drawn over the time.
                .min_w(px(count as f32 * ICON_BUTTON - 6.).max(px(0.)))
                .child(meta_text(end).group_hover(group, |s| s.opacity(0.)))
                .child(icons.absolute().top_0().bottom_0().right(px(-6.))),
        )
}
