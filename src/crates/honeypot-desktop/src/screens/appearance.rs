//! The Appearance page of the Configuration: the look of the app, one tile for each theme. A
//! click applies it at once, and this machine remembers it.

use gpui_kit::*;

use crate::app::Shell;
use crate::appearance;
use crate::screens::global_settings::page_card;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c, raw};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::Theme;

const TILE_WIDTH: f32 = 176.;
const PREVIEW_HEIGHT: f32 = 96.;

/// The app in small, drawn with `theme` and not with the active one.
fn preview(theme: &Theme) -> Div {
    let line = |width: f32, color: theme::Color| {
        div()
            .h(px(5.))
            .w(relative(width))
            .rounded_full()
            .bg(raw(theme.color(color)))
    };
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_2()
        .bg(raw(theme.color(theme::BG)))
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(7.))
                .p_2()
                .overflow_hidden()
                .rounded(theme::radius_tiny())
                .border_1()
                .border_color(raw(theme.color(theme::BORDER)))
                .bg(raw(theme.color(theme::SURFACE)))
                .child(line(0.6, theme::TEXT))
                .child(line(0.9, theme::TEXT_SUBTLE))
                .child(line(0.75, theme::TEXT_SUBTLE))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(line(0.25, theme::ACCENT))
                        .child(line(0.25, theme::RUNNING)),
                ),
        )
}

fn label(choice: &Appearance) -> SharedString {
    tr(match choice {
        Appearance::System => "ui.appearance.system",
        Appearance::Light => "ui.appearance.light",
        Appearance::Dark => "ui.appearance.dark",
    })
}

fn tile(choice: Appearance, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let label = label(&choice);
    let picture = div()
        .flex()
        .h(px(PREVIEW_HEIGHT))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER));
    let picture = match &choice {
        // Half and half: it is one or the other.
        Appearance::System => picture
            .child(preview(&Theme::light()).rounded_l(theme::radius_small()))
            .child(preview(&Theme::dark()).rounded_r(theme::radius_small())),
        own => picture.child(preview(&own.theme(false)).rounded(theme::radius_small())),
    };
    let mark = if selected {
        AppIcon::CircleCheck
    } else {
        AppIcon::CircleTodo
    };
    let tile = div()
        .id(SharedString::from(format!("appearance-{choice:?}")))
        .flex()
        .flex_col()
        .gap_2()
        .w(px(TILE_WIDTH))
        .p_2()
        .rounded(theme::radius())
        .border_1()
        .cursor_pointer()
        .role(Role::RadioButton)
        .aria_label(label.clone())
        .aria_selected(selected)
        .child(picture)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_secondary())
                .font_weight(FontWeight::MEDIUM)
                .child(icon(mark, ICON))
                .child(div().min_w_0().truncate().child(label)),
        )
        .on_click(cx.listener(move |_, _, window, cx| {
            appearance::choose(choice.clone(), window, cx);
        }));
    focusable(if selected {
        tile.bg(c(theme::SURFACE_MUTED))
            .border_color(c(theme::TEXT))
    } else {
        tile.border_color(c(theme::BORDER))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    })
}

pub fn render(cx: &mut Context<Shell>) -> AnyElement {
    let chosen = appearance::chosen(cx);
    let mut tiles = div().flex().flex_wrap().gap_3();
    for choice in Appearance::OWN {
        let selected = choice == chosen;
        tiles = tiles.child(tile(choice, selected, cx));
    }
    let page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(page_title(tr("ui.appearance.title")))
        .child(muted(tr("ui.appearance.subtitle")))
        .child(
            page_card("ui.appearance.themes")
                .child(tiles)
                .child(muted(tr("ui.appearance.system.help"))),
        );
    div()
        .id("appearance")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}
