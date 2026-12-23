//! The search in the text of a terminal. Ctrl+F opens it; in a program that takes the whole
//! screen (vim, less), Ctrl+F is its own and Ctrl+Shift+F opens the search.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_terminal::Finder;

use super::search_bar::search_bar;
use super::terminal_screen::TerminalScreen;
use honeypot_ui::i18n::tr;

pub(super) struct TerminalSearch {
    input: Entity<InputState>,
    pub(super) finder: Finder,
}

impl TerminalScreen {
    /// Opens the search, or gives it the cursor back.
    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            let input = search.input.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.terminal.search.words")));
        cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
            match event {
                InputEvent::Change => {
                    let words = input.read(cx).value();
                    // Blanks alone are everywhere.
                    let words = if words.trim().is_empty() { "" } else { &*words };
                    let finder = Finder::new(words);
                    if let Some(search) = &mut this.search {
                        search.finder = finder;
                    }
                    this.find(0, cx);
                }
                InputEvent::PressEnter { shift, .. } => {
                    this.find(if *shift { 1 } else { -1 }, cx);
                }
                _ => {}
            }
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.search = Some(TerminalSearch {
            input,
            finder: Finder::new(""),
        });
        cx.notify();
    }

    /// The text stays where the match was, and the keyboard goes back to the shell.
    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn find(&mut self, by: isize, cx: &mut Context<Self>) {
        if let (Some(session), Some(search)) = (&self.session, &mut self.search) {
            session.find(&mut search.finder, by);
        }
        cx.notify();
    }

    /// Counts again when the text changed. Reading the whole past takes a while: at most once a
    /// second.
    pub(super) fn count_again(&mut self, cx: &mut Context<Self>) {
        if !self.stale {
            return;
        }
        if let (Some(session), Some(search)) = (&self.session, &mut self.search) {
            session.count(&mut search.finder);
            self.stale = false;
            cx.notify();
        }
    }
}

/// In the head of the tab, once open.
pub(super) fn bar(screen: &Entity<TerminalScreen>, cx: &App) -> Option<Div> {
    let search = screen.read(cx).search.as_ref()?;
    let (stepped, closed) = (screen.clone(), screen.clone());
    Some(search_bar(
        &search.input,
        (search.finder.at(), search.finder.total()),
        move |by, cx| stepped.update(cx, |screen, cx| screen.find(by, cx)),
        move |window, cx| closed.update(cx, |screen, cx| screen.close_search(window, cx)),
        cx,
    ))
}
