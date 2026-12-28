//! The button that sets how wide the conversations are, at the end of the line over them.

use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent_controls::choice;
use super::agent_talk::Reader;
use crate::app::Shell;
use crate::prefs;
use crate::screens::pickers::{Menu, below, menu_box, menu_title, toggle};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::ReadingWidth;

pub(super) fn button(reader: &Reader, color: Option<theme::Color>, cx: &mut Context<Shell>) -> Div {
    // Two agents side by side: only the menu of this one opens.
    let mut hasher = DefaultHasher::new();
    format!("{:?}", reader.agent).hash(&mut hasher);
    let menu = Menu::Width(hasher.finish());
    let open = reader.shell.open_menu == Some(menu);
    let button = icon_button(
        "agent-width",
        AppIcon::Width,
        tr("ui.talk.width"),
        IconBtnKind::Ghost,
    )
    .when_some(color, |b, color| b.text_color(c(color)))
    .aria_expanded(open)
    .when(open, |b| {
        b.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
    })
    .on_click(cx.listener(move |shell, _, _, cx| toggle(shell, menu, cx)));
    let list = open.then(|| {
        let now = prefs::reading_width();
        let mut view = menu_box("width-menu")
            .w(px(240.))
            .child(menu_title(tr("ui.talk.width")));
        for width in ReadingWidth::ALL {
            view = view.child(
                choice(
                    format!("width-{width:?}"),
                    width.name(),
                    None,
                    width == now,
                    theme::TEXT,
                )
                .on_click(cx.listener(move |shell, _, _, cx| {
                    prefs::set_reading_width(width);
                    shell.open_menu = None;
                    cx.notify();
                })),
            );
        }
        below(view, true)
    });
    div().relative().flex_none().child(button).children(list)
}
