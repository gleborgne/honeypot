//! The search in the conversation with an agent: a field, "1 of 4", the arrows. Ctrl+F opens it,
//! Enter goes to the match before (the search starts from the end), Esc closes it.

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::*;

use super::agent_talk::Reader;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;

/// Opens the search, or gives it the cursor back.
pub(super) fn open(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(search) = &shell.thread.page(tab).reading.search {
        search.input.clone().update(cx, |i, cx| i.focus(window, cx));
        return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.talk.search")));
    let of = tab.clone();
    cx.subscribe_in(
        &input,
        window,
        move |shell: &mut Shell, input, event: &InputEvent, _, cx| {
            let page = shell.thread.page_mut(&of);
            match event {
                InputEvent::Change => page.look_for(input.read(cx).value().trim().to_string()),
                InputEvent::PressEnter { shift, .. } => page.step_hit(if *shift { 1 } else { -1 }),
                _ => return,
            }
            cx.notify();
        },
    )
    .detach();
    input.update(cx, |i, cx| i.focus(window, cx));
    shell.thread.page_mut(tab).reading.open_search(input);
    cx.notify();
}

fn close(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    page.reading.search = None;
    // The page stays where the match was.
    page.reading.hold = true;
    window.focus(&shell.thread.focus, cx);
    cx.notify();
}

pub(super) fn bar(reader: &Reader, cx: &mut Context<Shell>) -> Option<Div> {
    let search = reader.page().reading.search.as_ref()?;
    let written = !search.input.read(cx).value().trim().is_empty();
    let count = match search.hits.len() {
        _ if !written => SharedString::default(),
        0 => tr("ui.talk.search.none"),
        total => trf(
            "ui.talk.search.count",
            &[
                ("n", (search.at + 1).to_string()),
                ("total", total.to_string()),
            ],
        ),
    };
    let arrow = |id: &'static str, name, label, step: isize, cx: &mut Context<Shell>| {
        let tab = reader.tab.clone();
        icon_button(id, name, tr(label), IconBtnKind::Ghost).on_click(cx.listener(
            move |this, _, _, cx| {
                this.thread.page_mut(&tab).step_hit(step);
                cx.notify();
            },
        ))
    };
    let (escaped, closed) = (reader.tab.clone(), reader.tab.clone());
    Some(
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .justify_end()
            .gap_1()
            .on_action(
                cx.listener(move |this, _: &Escape, window, cx| close(this, &escaped, window, cx)),
            )
            .child(div().flex_1().min_w(px(120.)).max_w(px(320.)).child(
                Input::new(&search.input).small().prefix(icon_colored(
                    AppIcon::Search,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                )),
            ))
            .child(
                div()
                    .flex_none()
                    .min_w(px(70.))
                    .px_1()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(count),
            )
            .child(arrow(
                "search-previous",
                AppIcon::ChevronUp,
                "ui.talk.search.previous",
                -1,
                cx,
            ))
            .child(arrow(
                "search-next",
                AppIcon::ChevronDown,
                "ui.talk.search.next",
                1,
                cx,
            ))
            .child(
                icon_button(
                    "search-close",
                    AppIcon::Close,
                    tr("ui.talk.search.close"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| close(this, &closed, window, cx))),
            ),
    )
}
