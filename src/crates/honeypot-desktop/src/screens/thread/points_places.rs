//! The places a point is written on in the page of the task: what is selected in a document or in a
//! terminal, and how to come back to a passage, a file or a message.

use gpui_kit::*;
use honeypot_core::PointPlace;

use super::document_state::{self, Sheet};
use super::{document_links, document_page, document_passage, document_text, open_tab, reload};
use crate::app::Shell;
use honeypot_view::tabs::Tab;

/// How many draws a document may take to be on screen.
const FRAMES: u8 = 60;

/// A part of a document to come back to.
#[derive(Clone)]
pub struct Passage {
    /// The version it was read in.
    pub version: u32,
    pub section: Option<String>,
    /// The words of that time.
    pub excerpt: String,
}

/// The passage picked in the document of this tab.
pub fn document_place(shell: &Shell, tab: &Tab) -> Option<PointPlace> {
    let Tab::Document(name) = tab else {
        return None;
    };
    let paper = &shell.thread.page(tab).paper;
    let picked = paper.passage.picked.as_ref()?;
    let titles = paper.sheet.as_ref().map(|sheet| &sheet.outline);
    let title = (titles.into_iter().flatten()).rfind(|title| title.block <= picked.first());
    Some(PointPlace::Document {
        name: name.clone(),
        version: document_state::shown(shell, tab)?.shown_version,
        section: title.map(|title| title.text.clone()),
        excerpt: picked.quote.clone(),
    })
}

/// The menu of a passage gives way to the note written about it.
pub fn leave_passage(shell: &mut Shell, cx: &mut Context<Shell>) {
    let tabs = shell.thread.tabs();
    let tab = tabs.panes()[tabs.focus()].active().clone();
    if matches!(tab, Tab::Document(_)) {
        super::document_passage::click_out(shell, &tab, cx);
    }
}

/// What is selected in the terminal that has the keyboard.
pub fn terminal_selection(shell: &Shell, window: &Window, cx: &App) -> Option<String> {
    let mut screens = shell.thread.terminals();
    let screen = screens.find(|screen| screen.read(cx).focus.is_focused(window))?;
    screen.read(cx).selected()
}

/// `repo`: the repository it is in, when the task has several.
pub fn open_file(
    shell: &mut Shell,
    repo: Option<String>,
    path: String,
    line: Option<u32>,
    cx: &mut Context<Shell>,
) {
    document_links::open_in(shell, repo, path, line, cx);
}

/// The name of a message among the places of the conversation.
pub(super) fn message_place(entry: &str) -> String {
    format!("message-{entry}")
}

pub fn open_message(shell: &mut Shell, entry: &str, cx: &mut Context<Shell>) {
    open_tab(shell, Tab::Home, cx);
    let page = shell.thread.page_mut(&Tab::Home);
    page.show_all = true;

    page.paper.go_to(message_place(entry));
    shell.thread.prefer_talk = true;
    super::show_talk(shell, cx);
    cx.notify();
}

/// Opens a document where these words are: in the last version, else in the one they were read in,
/// else at their section.
pub fn open_document_at(
    shell: &mut Shell,
    name: &str,
    passage: Passage,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let tab = Tab::Document(name.to_owned());
    open_tab(shell, tab.clone(), cx);
    let last = shell.thread.page(&tab).document.as_ref();
    let last = last.map(|detail| detail.summary.version);
    if let Some(last) = last {
        document_page::show_version(shell, &tab, last, cx);
    }
    go(shell, tab, passage, FRAMES, window, cx);
}

/// A line of the passage that is in the text.
fn words(sheet: &Sheet, excerpt: &str) -> Option<String> {
    let mut lines = excerpt.lines().map(str::trim).filter(|l| !l.is_empty());
    let shown = |line: &str| sheet.blocks.iter().any(|block| block.text.contains(line));
    lines.find(|line| shown(line)).map(str::to_owned)
}

fn go(
    shell: &mut Shell,
    tab: Tab,
    passage: Passage,
    left: u8,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let read = document_state::shown(shell, &tab).map(|d| (d.shown_version, d.summary.version));
    let sheet = shell.thread.page(&tab).paper.sheet.as_ref();
    if let (Some((shown, last)), Some(sheet)) = (read, sheet) {
        if let Some(words) = words(sheet, &passage.excerpt) {
            if document_passage::pick(shell, &tab, &words, cx) {
                return;
            }
        } else if shown == last && passage.version < last {
            document_page::show_version(shell, &tab, passage.version, cx);
            reload(shell);
        } else if shown == passage.version || shown == last {
            let title = passage.section.as_ref().and_then(|section| {
                let mut titles = sheet.outline.iter();
                titles.position(|title| &title.text == section)
            });
            if let Some(title) = title {
                let paper = &mut shell.thread.page_mut(&tab).paper;
                paper.go_to(document_text::title_place(title));
                cx.notify();
            }
            return;
        }
    }
    if left > 0 {
        cx.on_next_frame(window, move |shell, window, cx| {
            go(shell, tab, passage, left - 1, window, cx);
        });
        cx.notify();
    }
}
