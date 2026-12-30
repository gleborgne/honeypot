//! What the cards of the Board have in common: their frame, the sign and the title of the task,
//! and the sentence that says where it stands.

use gpui_kit::*;

use super::{Drawn, meta};
use crate::app::Shell;
use crate::screens::{machine_notice, project_sheet};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{self, Group, Mood, Row, Say, Sign, is_new, sign};

/// The line of a title.
const TITLE_LINE: f32 = 21.;

/// The line of a sentence.
pub(super) const TEXT_LINE: f32 = 21.;

/// A card is one button: a click opens its task.
pub(super) fn frame(drawn: &Drawn, row: &Row) -> Stateful<Div> {
    let task = &row.task;
    let shape = focusable(
        div()
            .id(format!("card-{}", task.id))
            .flex()
            .flex_col()
            .min_w_0()
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone()),
    );
    match drawn.shell.store.silent_place(&task.id) {
        Some(_) => machine_notice::stale(shape),
        None => shape,
    }
}

/// The sign, the title, "New", and since when.
pub(super) fn title_row(drawn: &Drawn, row: &Row, say: &Say) -> Div {
    let cut = drawn.cut_for(&row.task.id);
    // What goes on without the human is known at that hour, and not later.
    let when = match cut.filter(|_| row.group == Group::Moving) {
        Some(known) => known.hour(drawn.clock),
        None => match drawn.shell.update.on_card(&row.task.id) {
            Some((word, _)) => word,
            None => row.when.clone(),
        },
    };
    title_line(drawn, row, when, Some(sign_of(drawn, row, say)))
}

/// The same for a task that waits: its sign is the square beside its words.
pub(super) fn asked_title(drawn: &Drawn, row: &Row) -> Div {
    title_line(drawn, row, row.when.clone(), None)
}

fn title_line(drawn: &Drawn, row: &Row, when: String, sign: Option<Div>) -> Div {
    let when = match board::kind_word(row) {
        Some(kind) if !when.is_empty() => format!("{kind} · {when}"),
        Some(kind) => kind,
        None => when,
    };
    let title = div()
        .flex_1()
        .min_w_0()
        .font_family(theme::display())
        .line_height(px(TITLE_LINE))
        .line_clamp(2)
        .text_ellipsis()
        .text_size(theme::text_lead())
        .font_weight(FontWeight::SEMIBOLD)
        .child(row.task.title.clone());
    div()
        .flex()
        .gap_2()
        .children(sign)
        .child(title)
        .children(is_new(row, &drawn.scene, drawn.visit).then(new_badge))
        .child(
            meta(when)
                .flex_none()
                .whitespace_nowrap()
                .line_height(px(TITLE_LINE)),
        )
}

fn sign_of(drawn: &Drawn, row: &Row, say: &Say) -> Div {
    let silent = drawn.shell.store.silent_place(&row.task.id).is_some();
    let cut = drawn.cut_for(&row.task.id).is_some();
    let alert = drawn.scene.alert(&row.task);
    sign_box(sign(row, say, alert, silent, cut), cut)
}

/// The sign of the card of this task, for a list that is not made of cards.
pub(super) fn row_sign(drawn: &Drawn, row: &Row) -> Div {
    sign_of(drawn, row, &board::sentence(row, &drawn.scene))
}

pub(super) fn sign_box(sign: Sign, faded: bool) -> Div {
    let icon = |name, color| icon_colored(name, ICON, color).into_any_element();
    let mark = match sign {
        Sign::Yours => status_dot(Some(theme::ACCENT)).into_any_element(),
        Sign::Working => status_dot(Some(theme::RUNNING)).into_any_element(),
        Sign::Silent => status_dot(None).into_any_element(),
        Sign::Offline => icon(AppIcon::Offline, theme::TEXT_SUBTLE),
        Sign::Done => icon(AppIcon::CircleCheck, theme::SUCCESS),
        Sign::GivenUp => icon(AppIcon::Close, theme::TEXT_SUBTLE),
        Sign::Circles => icon(AppIcon::InCircles, theme::DANGER),
        Sign::Stuck => icon(AppIcon::Stuck, theme::DANGER),
        Sign::Waits => icon(AppIcon::Clock, theme::TEXT_SUBTLE),
    };
    let fades = faded && sign == Sign::Yours;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(ICON))
        .h(px(TITLE_LINE))
        .opacity(if fades { FADED } else { 1. })
        .child(mark)
}

/// Something came in this task since the last visit, and nobody opened it yet.
pub(super) fn new_badge() -> Div {
    div()
        .flex_none()
        .h(px(18.))
        .mt(px(1.5))
        .px_2()
        .rounded_full()
        .bg(c(theme::SURFACE_MUTED))
        .line_height(px(18.))
        .text_size(theme::text_tiny())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .whitespace_nowrap()
        .child(tr("ui.since.badge"))
}

/// Two lines at most; the task shows the whole text. The words of an agent say whose they are.
pub(super) fn sentence(say: &Say) -> Div {
    let color = match say.mood {
        Mood::Alert => theme::DANGER,
        _ => theme::TEXT,
    };
    let text = div()
        .min_w_0()
        .line_height(px(TEXT_LINE))
        .line_clamp(2)
        .text_ellipsis()
        .text_color(c(color))
        .child(told(say, color));
    let by = say.quoted.as_ref().map(|quoted| {
        meta(quoted.words.clone())
            .flex_none()
            .line_height(px(TEXT_LINE))
    });
    div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .min_w_0()
        .gap_x_2()
        .child(text)
        .children(by)
}

/// The sentence, its first words drawn stronger, in `color`.
pub(super) fn told(say: &Say, color: theme::Color) -> StyledText {
    let lead = say.lead.as_ref().map(|lead| {
        let style = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            color: Some(c(color)),
            ..HighlightStyle::default()
        };
        (0..lead.len(), style)
    });
    StyledText::new(say.whole()).with_highlights(lead)
}

/// The project and the machine of the task, at the start of the last line of a card.
pub(super) fn place(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let project = honeypot_view::board::linked_text(&row.task);
    let project = (!project.is_empty()).then(|| {
        let words = super::mono_label(project).max_w(relative(0.4));
        project_sheet::project_label(shell, &row.task, "card", words, cx)
    });
    let machine = machine_notice::badge(&shell.store, &row.task.id);
    let machine = machine.map(IntoElement::into_any_element);
    project.into_iter().chain(machine).collect()
}
