//! Shared building blocks: buttons, icons, chips, status dots, step boxes, tabs, cards.
//! They only know the theme tokens; screens add behavior (`on_click`, ...).

mod icons;

pub use honeypot_view::style::BtnKind;
pub use icons::*;

use gpui_kit::base::SelectableText;
use gpui_kit::*;

use crate::layers;
use crate::theme::{self, c};
use honeypot_view::viewmodel::TagKind;

/// A button. The caller adds `.on_click(cx.listener(..))`.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    kind: BtnKind,
) -> Stateful<Div> {
    let label = label.into();
    button_base(id, kind).aria_label(label.clone()).child(label)
}

/// A text button with a leading icon: the main action of a view or of a dialog.
pub fn button_with_icon(
    id: impl Into<ElementId>,
    name: AppIcon,
    label: impl Into<SharedString>,
    kind: BtnKind,
) -> Stateful<Div> {
    let label = label.into();
    button_base(id, kind)
        .aria_label(label.clone())
        .gap_1p5()
        .child(icon(name, ICON_SMALL))
        .child(label)
}

/// How a [`square_button`] looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SquareKind {
    Primary,
    /// White with a border.
    Outline,
    Ghost,
    /// Red: a press stops what is going on.
    Danger,
    /// In the head of a task, over yellow, blue or white: a veil, and the colour of the text there.
    Head,
}

/// A 40 px icon button: the actions of the header, of the cards and of the rows. The first of
/// `lines` is its tooltip and its accessible name.
pub fn square_button(
    id: impl Into<ElementId>,
    name: AppIcon,
    lines: Vec<SharedString>,
    kind: SquareKind,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TALL))
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(lines.first().cloned().unwrap_or_default())
        .child(icon(name, ICON));
    let base = match kind {
        SquareKind::Primary => base
            .bg(c(theme::TEXT))
            .text_color(c(theme::SURFACE))
            .hover(|s| s.bg(c(theme::PRIMARY_HOVER))),
        SquareKind::Outline => base
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
        SquareKind::Ghost => base
            .text_color(c(theme::TEXT_SUBTLE))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))),
        SquareKind::Danger => base.bg(c(theme::DANGER_BG)).text_color(c(theme::DANGER)),
        SquareKind::Head => base.bg(theme::veil(0.09)).hover(|s| s.bg(theme::veil(0.2))),
    };
    with_tooltip_lines(focusable(base), lines)
}

/// Height of the buttons that answer or launch, on the cards and the rows.
pub const TALL: f32 = 40.;

/// Makes a button as high as a [`square_button`].
pub fn tall(button: Stateful<Div>) -> Stateful<Div> {
    button
        .h(px(TALL))
        .px_4()
        .text_size(theme::text_body())
        .font_weight(FontWeight::SEMIBOLD)
}

/// Makes a button as low as it can be: the answers inside a card.
pub fn low(button: Stateful<Div>) -> Stateful<Div> {
    button.h(px(28.)).px(px(10.))
}

/// Height of the buttons of a card.
pub const CARD_BUTTON: f32 = 36.;

/// Makes a button one of a card: the title above it stays the strongest thing there.
pub fn card_button(button: Stateful<Div>) -> Stateful<Div> {
    button
        .h(px(CARD_BUTTON))
        .px(px(14.))
        .rounded(theme::radius())
        .text_size(theme::text_body())
        .font_weight(FontWeight::SEMIBOLD)
}

/// A [`square_button`] as high as a [`card_button`].
pub fn card_square(button: Stateful<Div>) -> Stateful<Div> {
    button
        .size(px(CARD_BUTTON))
        .flex_none()
        .rounded(theme::radius())
}

/// A turning loader, 16 px, in the color of its parent.
pub fn spinner(id: impl Into<ElementId>) -> impl IntoElement {
    Spinner(id.into())
}

#[derive(IntoElement)]
struct Spinner(ElementId);

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        // Let GPUI rotate the painted sprite. A view animation invalidates all its
        // ancestors, including the cached page behind an editor.
        svg()
            .path(lucide(AppIcon::Spinner).path())
            .text_color(window.text_style().color)
            .size(px(ICON))
            .flex_none()
            .with_timed_transformation(
                TimedTransformation::rotation(
                    std::time::Duration::from_millis(900),
                    Transformation::default(),
                )
                .with_max_fps(24.),
            )
            .id(self.0)
    }
}

/// The ground of a dark [`square_button`] whose action runs: the caller puts a [`spinner`] in it.
pub fn square_ground(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TALL))
        .rounded(theme::radius_small())
        .text_color(c(theme::SURFACE))
        .role(Role::Button)
}

/// A thin bar filled up to `done` (0 to 1).
pub fn progress_bar(done: f32, color: theme::Color) -> Div {
    div()
        .h(px(6.))
        .rounded_full()
        .overflow_hidden()
        .bg(c(theme::BORDER))
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(done.clamp(0., 1.)))
                .bg(c(color)),
        )
}

/// How much something fades when it cannot be used, or when nobody knows whether it still holds.
pub const FADED: f32 = 0.45;

/// A button shown but not usable now (an action in progress, or not possible yet). It leaves
/// the keyboard tab order.
pub fn disabled(button: Stateful<Div>) -> Stateful<Div> {
    button.opacity(FADED).cursor_default().tab_stop(false)
}

/// The same for a dark button: only its ground fades, so that its words stay readable.
pub fn disabled_primary(button: Stateful<Div>) -> Stateful<Div> {
    button
        .bg(c(theme::TEXT).opacity(FADED))
        .border_color(transparent_black())
        .cursor_default()
        .tab_stop(false)
}

/// Makes a clickable element reachable with Tab, activated with Enter or Space (GPUI turns
/// them into a click), and shows the focus ring when focus came from the keyboard.
pub fn focusable(element: Stateful<Div>) -> Stateful<Div> {
    element.tab_index(0).focus_visible(theme::focus_ring)
}

/// [`focusable`] for a row that fills its container edge to edge: what clips the rows would hide
/// a ring around it, so its ground says it.
pub fn focusable_inset(element: Stateful<Div>) -> Stateful<Div> {
    element
        .tab_index(0)
        .focus_visible(|s| s.bg(c(theme::SURFACE_MUTED)))
}

fn button_base(id: impl Into<ElementId>, kind: BtnKind) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(12.))
        .h(px(32.))
        .rounded(theme::radius_small())
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .role(Role::Button);
    let base = focusable(base);
    let base = match kind {
        BtnKind::Primary => base
            .bg(c(theme::TEXT))
            .text_color(c(theme::SURFACE))
            .font_weight(FontWeight::SEMIBOLD)
            .border_1()
            .border_color(c(theme::TEXT)),

        BtnKind::Secondary => base
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .border_1()
            .border_color(c(theme::BORDER_STRONG)),
        BtnKind::Danger => base
            .bg(c(theme::SURFACE))
            .text_color(c(theme::DANGER))
            .border_1()
            .border_color(c(theme::DANGER_BORDER)),
        BtnKind::Ghost => base
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .border_1()
            .border_color(transparent_black()),
        BtnKind::HoneyMain => base
            .bg(c(theme::ON_ACCENT))
            .text_color(c(theme::HONEY_LOGO))
            .font_weight(FontWeight::SEMIBOLD),
        BtnKind::Honey => base
            .bg(c(theme::HONEY_LOGO))
            .text_color(c(theme::ON_ACCENT)),
    };
    match kind {
        BtnKind::Primary => base.hover(|s| {
            s.bg(c(theme::PRIMARY_HOVER))
                .border_color(c(theme::PRIMARY_HOVER))
        }),
        BtnKind::Danger => base.hover(|s| s.bg(c(theme::DANGER_BG))),
        BtnKind::HoneyMain => base.hover(|s| s.bg(c(theme::ON_ACCENT_MUTED))),
        BtnKind::Honey => base.hover(|s| s.bg(c(theme::HONEY_FULL))),
        _ => base.hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    }
}

/// Colors of a tag: `(background, text)`.
pub fn tag_colors(kind: TagKind) -> (Hsla, Hsla) {
    match kind {
        TagKind::Wait => (theme::accent_soft(), c(theme::ACCENT_TEXT_ON_SOFT)),
        TagKind::Info => (c(theme::SURFACE_MUTED), c(theme::TEXT_STRONG_MUTED)),
        TagKind::Ok => (c(theme::SUCCESS_BG), c(theme::SUCCESS_TEXT)),
        TagKind::Run => (c(theme::RUNNING_BG), c(theme::RUNNING_TEXT)),
        TagKind::Bad => (c(theme::DANGER_BG), c(theme::DANGER)),
    }
}

/// Small rounded label of a card.
pub fn tag(text: impl Into<SharedString>, kind: TagKind) -> Div {
    let (bg, fg) = tag_colors(kind);
    div()
        .flex_none()
        .px(px(8.))
        .rounded_full()
        .bg(bg)
        .text_color(fg)
        .text_size(theme::text_meta())
        .child(text.into())
}

/// A small red pill with an icon and a tooltip: the "stuck" badge of a task (the tooltip says
/// why, in one line) and the "overdue" marker of a decision.
pub fn alert_pill(
    id: impl Into<ElementId>,
    name: AppIcon,
    text: impl Into<SharedString>,
    tip: impl Into<SharedString>,
) -> Stateful<Div> {
    let pill = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px(px(8.))
        .rounded_full()
        .bg(c(theme::DANGER_BG))
        .text_color(c(theme::DANGER))
        .text_size(theme::text_meta())
        .child(icon(name, 12.))
        .child(text.into());
    with_tooltip(pill, tip.into())
}

/// A pill with free colors (status chip of the cockpit header).
pub fn chip(
    text: impl Into<SharedString>,
    bg: theme::Color,
    fg: theme::Color,
    dot: Option<theme::Color>,
) -> Div {
    let mut row = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1p5()
        .px(px(10.))
        .py(px(2.))
        .rounded_full()
        .bg(c(bg))
        .text_color(c(fg))
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM);
    if let Some(dot) = dot {
        row = row.child(div().size(px(7.)).rounded_full().bg(c(dot)));
    }
    row.child(text.into())
}

/// Filled dot, or a ring when `color` is `None` ("to do").
pub fn status_dot(color: Option<theme::Color>) -> Div {
    let dot = div().flex_none().size(px(9.)).rounded_full();
    match color {
        Some(color) => dot.bg(c(color)),
        None => dot.border_1().border_color(c(theme::TEXT_SUBTLE)),
    }
}

/// A small round list bullet, drawn as a div (never a glyph). Sits in a `flex()` row.
pub fn bullet() -> Div {
    div()
        .flex_none()
        .pt(px(8.))
        .child(div().size(px(4.)).rounded_full().bg(c(theme::TEXT_SUBTLE)))
}

/// A tab of a tab bar. The caller adds `.on_click(..)`.
pub fn tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    let base = focusable(
        div()
            .id(id)
            .px(px(12.))
            .py(px(8.))
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .role(Role::Tab)
            .aria_label(label.clone())
            .border_b_2(),
    );
    // Selected: `text` underline and 600 weight (DESIGN.md "Tabs"); the accent is not a
    // selection color.
    let base = if selected {
        base.text_color(c(theme::TEXT))
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(c(theme::TEXT))
    } else {
        base.text_color(c(theme::TEXT_SUBTLE))
            .border_color(c(theme::SURFACE))
            .hover(|s| s.text_color(c(theme::TEXT)))
    };
    base.child(label)
}

/// A selectable option (orchestration, mode, repo checkbox). The caller adds `.on_click(..)`.
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    let base = focusable(
        div()
            .id(id)
            .px(px(10.))
            .py(px(5.))
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .border_1(),
    );
    // Selected: neutral, like the selected task (`text` border on `surface-muted`).
    let base = if selected {
        base.bg(c(theme::SURFACE_MUTED))
            .border_color(c(theme::TEXT))
            .text_color(c(theme::TEXT))
            .font_weight(FontWeight::MEDIUM)
    } else {
        base.bg(c(theme::SURFACE))
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    };
    base.child(label)
}

/// White panel with a border.
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius())
}

pub fn page_title(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::display())
        .text_size(theme::text_page_title())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT))
        .child(text.into())
}

/// Small grey heading above a block.
pub fn section_label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

pub fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

pub fn empty_state(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .p_8()
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// An empty state with a large muted icon above its text.
pub fn empty_state_icon(name: AppIcon, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .p_8()
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon_colored(name, ICON_EMPTY, theme::BORDER_STRONG))
        .child(div().max_w(px(420.)).text_center().child(text.into()))
}

/// A small heading with a leading icon (side panels, detail sections).
pub fn section_label_icon(name: AppIcon, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(name, ICON_SMALL))
        .child(text.into())
}

/// The panel of a modal dialog: `width` wide, never more than 92 % of the window, so its text
/// wraps on a small window instead of running off the edges. In a low window it reaches the bar of
/// [`modal`], which moves the window: it hides it, or its first buttons could not be clicked.
pub fn modal_panel(width: f32) -> Div {
    card()
        .occlude()
        .w(px(width))
        .max_w(relative(0.92))
        .p_5()
        .gap_4()
        .rounded(theme::radius_section())
        .shadow(theme::shadow_floating())
}

/// A modal dialog over the whole window: the scrim, which blocks the screen below, and the
/// panel centred on it. Build the panel with [`modal_panel`], its title with [`dialog_title`].
/// It takes the keyboard, keeps it and gives it back: see [`crate::layers`].
pub fn modal(id: impl Into<ElementId>, panel: Div) -> AnyElement {
    let id = id.into();
    let panel = layers::rising(id.clone(), panel);
    layers::over(id, layers::Shade::Dialog, |layer| centred(layer, panel))
}

/// A [`modal`] that is there at once: for what is opened from the keyboard, many times a day.
pub fn modal_at_once(id: impl Into<ElementId>, panel: Div) -> AnyElement {
    layers::over_at_once(id, layers::Shade::Dialog, |layer| centred(layer, panel))
}

fn centred(layer: Stateful<Div>, panel: impl IntoElement) -> Stateful<Div> {
    // The scrim covers the bar of the window: its top still moves the window.
    let bar = div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(40.))
        .window_control_area(WindowControlArea::Drag);
    let layer = layer.flex().items_center().justify_center();
    layer.child(bar).child(panel)
}

/// The title row of a dialog: the title, then its "close" icon button on the right.
pub fn dialog_title(title: impl Into<SharedString>, close: Stateful<Div>) -> Div {
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme::display())
                .text_size(theme::text_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
        .child(close)
}

/// The "close" icon button of a dialog; `enabled: false` greys it out while the dialog works.
pub fn dialog_close(id: impl Into<ElementId>, enabled: bool) -> Stateful<Div> {
    let label = crate::i18n::tr("ui.icons.close");
    if enabled {
        icon_button(id, AppIcon::Close, label, IconBtnKind::Ghost)
    } else {
        icon_button_disabled(id, AppIcon::Close, label)
    }
}

/// The dark card over a screen that says what was just done, then its `actions`
/// ([`said_action`]).
pub fn said_card(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    actions: impl IntoIterator<Item = Stateful<Div>>,
) -> Stateful<Div> {
    said_card_signed(id, None, text, actions)
}

/// A [`said_card`] with a sign before its words: done, at work, failed.
pub fn said_card_signed(
    id: impl Into<ElementId>,
    sign: Option<AnyElement>,
    text: impl Into<SharedString>,
    actions: impl IntoIterator<Item = Stateful<Div>>,
) -> Stateful<Div> {
    let sign = sign.map(|sign| {
        div()
            .flex_none()
            .text_color(c(theme::ON_INVERSE))
            .child(sign)
    });
    div()
        .id(id)
        .occlude()
        .flex()
        .items_center()
        .gap_2()
        .max_w(px(720.))
        .pl_4()
        .pr_2()
        .py_2()
        .rounded(theme::radius_menu())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
        .shadow(theme::shadow_floating())
        .children(sign)
        .child(div().min_w_0().truncate().child(text.into()))
        .children(actions)
}

/// The same in the status bar, one line high: its words are cut, and whole on hover.
pub fn said_line(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    actions: impl IntoIterator<Item = Stateful<Div>>,
) -> Stateful<Div> {
    let text = text.into();
    let words = div()
        .id("said-words")
        .min_w_0()
        .truncate()
        .child(text.clone());
    let actions = actions
        .into_iter()
        .map(|action| action.h(px(20.)).font_weight(FontWeight::SEMIBOLD));
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .max_w(px(720.))
        .h(px(22.))
        .pl_3()
        .pr_1()
        .rounded(theme::radius_small())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
        .text_size(theme::text_meta())
        .child(with_tooltip(words, text))
        .children(actions)
}

/// A button of a [`said_card`], without its content.
pub fn said_action(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .h(px(32.))
            .px_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.into())
            .hover(|s| s.bg(c(theme::INVERSE_HOVER))),
    )
}

/// Plain text the human can select with the mouse and copy with Ctrl+C. `id` is unique on the
/// screen: the selection is kept under it. Markdown has its own: `markdown(..).selectable(true)`.
pub fn selectable(id: impl Into<SharedString>, text: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .cursor_text()
        .child(SelectableText::new(id.into(), text))
}

/// Monospace block (YAML, commands).
pub fn mono_block(text: impl IntoElement) -> Div {
    div()
        .p_3()
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_SOFT))
        .border_1()
        .border_color(c(theme::BORDER))
        .font_family(theme::mono())
        .text_size(theme::text_log())
        .text_color(c(theme::TEXT))
        .child(text)
}
