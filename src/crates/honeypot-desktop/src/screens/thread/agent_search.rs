//! The search in the conversation with an agent. Ctrl+F opens it.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;

use super::agent_talk::Reader;
use super::search_bar::search_bar;
use crate::app::Shell;
use honeypot_ui::i18n::tr;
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
    let (stepped, closed) = (reader.tab.clone(), reader.tab.clone());
    let (steps, closes) = (cx.entity(), cx.entity());
    Some(search_bar(
        &search.input,
        (search.at, search.hits.len()),
        move |by, cx| {
            steps.update(cx, |this, cx| {
                this.thread.page_mut(&stepped).step_hit(by);
                cx.notify();
            })
        },
        move |window, cx| closes.update(cx, |this, cx| close(this, &closed, window, cx)),
        cx,
    ))
}
