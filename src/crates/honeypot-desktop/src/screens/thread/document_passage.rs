//! A passage of a document, picked with the mouse or the keyboard, and what the human does with it:
//! a remark, a question, a note, a point. The words are kept until they leave.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::base::TextSelection;
use gpui_kit::component::input::TextareaState;
use gpui_kit::component::text::{RangeHighlight, TextViewState};
use gpui_kit::*;

use super::document_answers::{not_sent, words_field, written};
use super::document_state::{self, Sheet};
use super::state::Page;
use super::{document_notes, document_remarks, open_tab};
use crate::app::Shell;
use crate::screens::cut_notice::open_is_quiet;
use crate::screens::description::spawn_on;
use honeypot_client::ReactionKind;
use honeypot_client::board::Author;
use honeypot_ui::theme;
use honeypot_view::documents::{
    Confirmed, Gesture, See, Target, confirmed, gesture_form, gestures, reaction, target,
};
use honeypot_view::tabs::Tab;

/// How long "it is done" stays, with its "Undo".
const SAID: Duration = Duration::from_secs(12);
/// Half a line, around the place where the mouse was pressed or let go.
const HALF_LINE: f32 = 14.;
/// How much a passage with a remark is coloured, then the one being handled.
const SOFT: f32 = 0.18;
const STRONG: f32 = 0.36;

/// The passage picked in a document, and what is being done with it.
#[derive(Default)]
pub struct Passage {
    pub(super) picked: Option<Picked>,
    pub(super) step: Option<Step>,
    pub(super) words: Option<Entity<TextareaState>>,
    /// The line of the menu the keyboard is on.
    pub(super) cursor: usize,
    pub(super) sending: bool,
    pub(super) failed: Option<String>,
    /// Where the mouse was pressed on the text.
    pressed: Option<Point<Pixels>>,
    /// The keyboard goes back to the text at the next draw.
    refocus: bool,
    /// The parts of the text marked now; `None`: not known, the text changed.
    marked: Option<Marks>,
}

/// By block, parts of what is read there. `true`: the one that stands out.
type Marks = BTreeMap<usize, Vec<(Range<usize>, bool)>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The gestures.
    Menu,
    /// The words of a remark, that waits for the others.
    Remark,
    /// The words that go with one of them.
    Words(ReactionKind),
}

impl Step {
    /// Words are being written about the passage.
    fn writes(self) -> bool {
        self != Self::Menu
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picked {
    pub(super) quote: String,
    /// Blocks, with the part of their Markdown.
    pub(super) ranges: Vec<(usize, Range<usize>)>,
    /// Its place, from the corner of its first and last blocks.
    pub(super) top: Pixels,
    pub(super) bottom: Pixels,
    pub(super) left: Pixels,
    /// The block and the stop the keyboard is on.
    walk: Option<(usize, usize)>,
}

impl Picked {
    pub(super) fn first(&self) -> usize {
        self.ranges.first().map_or(0, |(block, _)| *block)
    }

    pub(super) fn last(&self) -> usize {
        self.ranges.last().map_or(0, |(block, _)| *block)
    }
}

/// What a gesture just did.
pub struct Said {
    pub(super) confirmed: Confirmed,
    /// Who got the question.
    to: Option<Author>,
    pub(super) undone: bool,
    pub(super) undoing: bool,
    pub(super) failed: Option<String>,
    ranges: Vec<(usize, Range<usize>)>,
    serial: u64,
}

impl Passage {
    /// What stays when the human goes to another task: their words.
    pub(super) fn left(&mut self) -> Self {
        Self {
            words: self.words.take(),
            ..Self::default()
        }
    }

    pub(super) fn has_words(&self, cx: &App) -> bool {
        self.words.as_ref().is_some_and(|words| written(words, cx))
    }

    /// The text under it changed.
    pub(super) fn drop_selection(&mut self) {
        self.picked = None;
        self.step = None;
        self.failed = None;
        self.marked = None;
    }

    /// One step back; `false`: nothing was open.
    pub(super) fn close(&mut self) -> bool {
        let open = self.step.take().is_some();
        self.failed = None;
        if open {
            self.refocus = true;
            if self.picked.as_ref().is_some_and(|p| p.walk.is_none()) {
                self.picked = None;
            }
        }
        open
    }
}

/// Esc: closes the menu or the form of a passage. Its words stay.
pub fn close(shell: &mut Shell) -> bool {
    let tab = shell.thread.tabs().active().clone();
    shell.thread.page_mut(&tab).paper.passage.close()
}

fn passage<'a>(shell: &'a mut Shell, tab: &Tab) -> &'a mut Passage {
    &mut shell.thread.page_mut(tab).paper.passage
}

/// Before each draw: marks the passage being handled, gives the keyboard back.
pub(super) fn settle(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let paper = &mut shell.thread.page_mut(tab).paper;
    if std::mem::take(&mut paper.passage.refocus)
        && let Some(focus) = &paper.focus
    {
        focus.focus(window, cx);
    }
    let Some(sheet) = &paper.sheet else {
        return;
    };
    let passage = &mut paper.passage;
    // While the menu of the mouse is open, the selection itself shows, and Ctrl+C copies it.
    let own = passage.picked.as_ref().filter(|picked| {
        picked.walk.is_some() || passage.step.is_some_and(Step::writes) || passage.sending
    });
    let picked = match (own, &paper.said) {
        (Some(picked), _) => picked.ranges.as_slice(),
        (None, Some(said)) if !said.undone && passage.picked.is_none() => said.ranges.as_slice(),
        _ => &[],
    };
    paper.remarks.place(sheet, cx);
    let mut wanted = Marks::new();
    paper.remarks.marks(&mut wanted);
    let mut all = true;
    for (block, range) in picked {
        let Some(view) = sheet.views.get(*block) else {
            continue;
        };
        let rendered = view.read(cx).rendered_text();
        // A text not parsed yet is marked at the next draw.
        all &= !rendered.as_str().is_empty();
        if let Some(range) = rendered.range_for_source(range.clone()) {
            wanted.entry(*block).or_default().push((range, true));
        }
    }
    if passage.marked.as_ref() == Some(&wanted) {
        return;
    }
    for (block, view) in sheet.views.iter().enumerate() {
        let before = passage.marked.as_ref().map(|marked| marked.get(&block));
        if before == Some(wanted.get(&block)) {
            continue;
        }
        let parts = wanted.get(&block);
        view.update(cx, |view, cx| match parts {
            Some(parts) => mark(view, parts, cx),
            None => view.clear_range_highlights(cx),
        });
    }
    passage.marked = all.then_some(wanted);
}

fn mark(view: &mut TextViewState, parts: &[(Range<usize>, bool)], cx: &mut Context<TextViewState>) {
    let color = |on: bool| theme::c(theme::RUNNING).opacity(if on { STRONG } else { SOFT });
    let parts = (parts.iter()).map(|(range, on)| RangeHighlight::new(range.clone(), color(*on)));
    let _ = view.set_range_highlights(parts, cx);
}

// ---------------------------------------------------------------- with the mouse

pub(super) fn press(shell: &mut Shell, tab: &Tab, at: Point<Pixels>) {
    passage(shell, tab).pressed = Some(at);
}

/// The mouse was let go: what it selected is the passage.
pub(super) fn release(
    shell: &mut Shell,
    tab: &Tab,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(from) = passage(shell, tab).pressed.take() else {
        return;
    };
    let (weak, tab) = (cx.entity().downgrade(), tab.clone());
    // The text knows its selection once it handled the same event.
    window.defer(cx, move |_, cx| {
        let _ = weak.update(cx, |shell, cx| pick_selected(shell, &tab, from, at, cx));
    });
}

fn pick_selected(
    shell: &mut Shell,
    tab: &Tab,
    from: Point<Pixels>,
    to: Point<Pixels>,
    cx: &mut Context<Shell>,
) {
    let paper = &mut shell.thread.page_mut(tab).paper;
    let Some(sheet) = &paper.sheet else {
        return;
    };
    let mut ranges = Vec::new();
    let mut quote = Vec::new();
    for (block, view) in sheet.views.iter().enumerate() {
        let view = view.read(cx);
        let text = view.selected_text();
        if let Some(range) = view.selected_source_range()
            && !text.trim().is_empty()
        {
            ranges.push((block, range));
            quote.push(text.trim().to_owned());
        }
    }
    let (Some((first, _)), Some((last, _))) = (ranges.first(), ranges.last()) else {
        // A click without a selection lets go of the passage of the keyboard.
        if paper.passage.step.is_none() && paper.passage.picked.take().is_some() {
            cx.notify();
        }
        return;
    };
    let first = sheet.views[*first].read(cx).bounds();
    let last = sheet.views[*last].read(cx).bounds();
    let half = px(HALF_LINE);
    let passage = &mut paper.passage;
    passage.picked = Some(Picked {
        quote: quote.join("\n"),
        top: (from.y.min(to.y) - half - first.top()).clamp(px(0.), first.size.height),
        bottom: (from.y.max(to.y) + half - last.top()).clamp(px(0.), last.size.height),
        left: (from.x.min(to.x) - first.left()).max(px(0.)),
        ranges,
        walk: None,
    });
    // Words being written stay with their gesture: only the passage changes.
    if !passage.step.is_some_and(Step::writes) {
        passage.step = Some(Step::Menu);
        passage.cursor = 0;
    }
    passage.failed = None;
    cx.notify();
}

/// A click elsewhere closes the menu, never what is being written.
pub(super) fn click_out(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let passage = passage(shell, tab);
    if passage.step == Some(Step::Menu) {
        passage.step = None;
        passage.picked = None;
        cx.notify();
    }
}

// ---------------------------------------------------------------- with the keyboard

/// The arrows walk from one passage to the next, Enter opens what can be done with it.
pub(super) fn key(
    shell: &mut Shell,
    tab: &Tab,
    event: &KeyDownEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let stroke = &event.keystroke;
    let menu = passage(shell, tab).step == Some(Step::Menu);
    let step = match stroke.key.as_str() {
        "down" => 1,
        "up" => -1,
        "enter" if menu => {
            let cursor = passage(shell, tab).cursor;
            run_line(shell, tab, cursor, window, cx);
            cx.stop_propagation();
            return;
        }
        "enter" => {
            let passage = passage(shell, tab);
            if passage.picked.is_some() {
                passage.step = Some(Step::Menu);
                passage.cursor = 0;
                cx.stop_propagation();
                cx.notify();
            }
            return;
        }
        "escape" if !menu && passage(shell, tab).picked.is_some() => {
            passage(shell, tab).picked = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        "c" if stroke.modifiers.secondary(cx) => {
            let picked = passage(shell, tab).picked.as_ref();
            if let Some(picked) = picked.filter(|picked| picked.walk.is_some()) {
                cx.write_to_clipboard(ClipboardItem::new_string(picked.quote.clone()));
                cx.stop_propagation();
            }
            return;
        }
        _ => return,
    };
    if stroke.modifiers.modified() {
        return;
    }
    cx.stop_propagation();
    if menu {
        let count = lines(shell, tab).len().max(1);
        let passage = passage(shell, tab);
        passage.cursor = (passage.cursor + count).wrapping_add_signed(step) % count;
    } else if passage(shell, tab).step.is_none() {
        TextSelection::clear(window, cx);
        walk(shell, tab, step, cx);
    }
    cx.notify();
}

fn walk(shell: &mut Shell, tab: &Tab, step: isize, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    let Some(sheet) = &page.paper.sheet else {
        return;
    };
    let stops: Vec<(usize, usize)> = (sheet.blocks.iter().enumerate())
        .flat_map(|(block, b)| (0..b.stops.len()).map(move |stop| (block, stop)))
        .collect();
    let passage = &mut page.paper.passage;
    let here = passage.picked.as_ref().and_then(|picked| picked.walk);
    let next = match here.and_then(|here| stops.iter().position(|stop| *stop == here)) {
        Some(ix) => ix.saturating_add_signed(step).min(stops.len() - 1),
        // The first passage in view, else the first one.
        None => {
            let area = page.scroll.bounds();
            let seen = |(block, _): &(usize, usize)| {
                sheet.views[*block].read(cx).bounds().top() >= area.top()
            };
            stops.iter().position(seen).unwrap_or(0)
        }
    };
    let Some(&(block, stop)) = stops.get(next) else {
        return;
    };
    let view = sheet.views[block].read(cx);
    let range = sheet.blocks[block].stops[stop].clone();
    let rendered = view.rendered_text();
    let quote = rendered
        .range_for_source(range.clone())
        .and_then(|range| rendered.as_str().get(range))
        .unwrap_or(&sheet.blocks[block].text[range.clone()])
        .trim()
        .to_owned();
    let place = view.bounds();
    // The rows of a table share its height.
    let count = sheet.blocks[block].stops.len() as f32;
    let row = place.size.height / count;
    let (top, bottom) = (row * stop as f32, row * (stop + 1) as f32);
    passage.picked = Some(Picked {
        quote,
        ranges: vec![(block, range)],
        top,
        bottom,
        left: px(0.),
        walk: Some((block, stop)),
    });
    let area = page.scroll.bounds();
    let mut offset = page.scroll.offset();
    let (high, low) = (place.top() + top - px(24.), place.top() + bottom + px(24.));
    if high < area.top() {
        offset.y += area.top() - high;
    } else if low > area.bottom() {
        offset.y -= (low - area.bottom()).min(high - area.top());
    }
    page.scroll.set_offset(offset);
}

/// A line of the menu: a gesture, the copy of the words, or a link of the passage, for who has no mouse.
pub(super) enum Line {
    /// A remark that waits for the others.
    Remark,
    Gesture(Gesture),
    Copy,
    Open(Target),
}

pub(super) fn lines(shell: &Shell, tab: &Tab) -> Vec<Line> {
    let Some(detail) = document_state::shown(shell, tab) else {
        return Vec::new();
    };
    let agents = shell.thread.agent_count() > 0;
    let gestures = gestures(&detail.summary.updated_by, agents);
    // Two lists of remarks would be one too many: those of a document leave from the document.
    let gestures = gestures
        .into_iter()
        .filter(|g| g.kind != ReactionKind::Review);
    let remark = agents.then_some(Line::Remark).into_iter();
    let mut lines: Vec<Line> = remark.chain(gestures.map(Line::Gesture)).collect();
    lines.push(Line::Copy);
    let paper = &shell.thread.page(tab).paper;
    let picked = paper.passage.picked.as_ref();
    if let (Some(picked), Some(sheet)) = (picked.filter(|p| p.walk.is_some()), &paper.sheet) {
        let documents = &shell.thread.documents;
        let names: Vec<&str> = documents.iter().map(|d| d.name.as_str()).collect();
        for (block, range) in &picked.ranges {
            let text = links_of(sheet, *block, range.clone());
            lines.extend(text.filter_map(|url| target(url, &names)).map(Line::Open));
        }
    }
    lines
}

/// The addresses of the links of a passage: `](address)`.
fn links_of(sheet: &Sheet, block: usize, range: Range<usize>) -> impl Iterator<Item = &str> {
    let text = &sheet.blocks[block].text;
    let text = text.get(range).unwrap_or(text);
    text.split("](").skip(1).filter_map(|rest| {
        let end = rest.find([')', ' '])?;
        Some(rest[..end].trim_matches(['<', '>']))
    })
}

pub(super) fn run_line(
    shell: &mut Shell,
    tab: &Tab,
    line: usize,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    match lines(shell, tab).into_iter().nth(line) {
        Some(Line::Remark) => {
            if !open_is_quiet(shell) {
                document_remarks::write(shell, tab, window, cx);
            }
        }
        Some(Line::Gesture(gesture)) => {
            if !open_is_quiet(shell) {
                write(shell, tab, gesture.kind, window, cx);
            }
        }
        Some(Line::Copy) => {
            let passage = passage(shell, tab);
            if let Some(picked) = &passage.picked {
                cx.write_to_clipboard(ClipboardItem::new_string(picked.quote.clone()));
            }
            passage.close();
            cx.notify();
        }
        Some(Line::Open(target)) => {
            passage(shell, tab).close();
            super::document_links::open(shell, target, window, cx);
        }
        None => {}
    }
}

// ---------------------------------------------------------------- the words

/// Opens the form of a gesture, with the words already written.
pub(super) fn write(
    shell: &mut Shell,
    tab: &Tab,
    kind: ReactionKind,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(detail) = document_state::shown(shell, tab) else {
        return;
    };
    let hint = gesture_form(kind, &detail.summary.updated_by).placeholder;
    open_words(shell, tab, Step::Words(kind), hint.into(), window, cx);
}

/// The one field of the forms: words stay when another gesture is chosen.
pub(super) fn open_words(
    shell: &mut Shell,
    tab: &Tab,
    step: Step,
    hint: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let known = passage(shell, tab).words.clone();
    let words = match known {
        Some(words) => {
            words.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
            words
        }
        None => {
            let tab = tab.clone();
            words_field(hint, window, cx, move |shell, window, cx| {
                send(shell, &tab, window, cx);
            })
        }
    };
    words.read(cx).focus_handle(cx).focus(window, cx);
    // The mark of the page takes over from the selection.
    TextSelection::clear(window, cx);
    let paper = &mut shell.thread.page_mut(tab).paper;
    paper.said = None;
    let passage = &mut paper.passage;
    passage.words = Some(words);
    passage.step = Some(step);
    passage.failed = None;
    cx.notify();
}

/// Back to the gestures; the words stay.
pub(super) fn change(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let passage = passage(shell, tab);
    passage.step = Some(Step::Menu);
    passage.failed = None;
    passage.cursor = 0;
    passage.refocus = true;
    cx.notify();
}

pub(super) fn close_words(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    passage(shell, tab).close();
    cx.notify();
}

pub(super) fn send(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(task), Tab::Document(name)) = (shell.thread.task.clone(), tab) else {
        return;
    };
    if open_is_quiet(shell) {
        return;
    }
    if passage(shell, tab).step == Some(Step::Remark) {
        return document_remarks::add(shell, tab, window, cx);
    }
    let Some(version) = document_state::shown(shell, tab).map(|detail| detail.shown_version) else {
        return;
    };
    let state = passage(shell, tab);
    let (Some(Step::Words(kind)), Some(picked), Some(words)) =
        (state.step, state.picked.clone(), state.words.clone())
    else {
        return;
    };
    if state.sending {
        return;
    }
    let sent = words.read(cx).value();
    let reaction = match reaction(kind, version, &picked.quote, &sent) {
        Ok(reaction) => reaction,
        Err(fault) => {
            state.failed = Some(fault);
            cx.notify();
            return;
        }
    };
    state.sending = true;
    state.failed = None;
    cx.notify();
    let (to, name, tab) = (task.clone(), name.clone(), tab.clone());
    spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.react(&to, &name, &reaction),
        move |shell, result, window, cx| {
            let result = result.map_err(|error| not_sent(shell, error));
            let Some(page) = shell.thread.page_of(&task, &tab) else {
                return;
            };
            let passage = &mut page.paper.passage;
            passage.sending = false;
            match result {
                Ok(reacted) => {
                    // Words typed since are the next ones: they stay, with their passage.
                    let same = words.read(cx).value() == sent;
                    if same {
                        words.update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    // Another passage may be open already.
                    if same && passage.picked.as_ref() == Some(&picked) {
                        passage.close();
                        passage.picked = None;
                    }
                    page.paper.remarks.said = None;
                    page.paper.said = Some(Said {
                        confirmed: confirmed(kind, &reacted),
                        to: reacted.to,
                        undone: false,
                        undoing: false,
                        failed: None,
                        ranges: picked.ranges,
                        serial: SERIAL.fetch_add(1, Ordering::Relaxed),
                    });
                    fade(task, tab, window, cx);
                }
                Err(why) => passage.failed = Some(why),
            }
            cx.notify();
        },
    );
}

// ---------------------------------------------------------------- what it did

/// The next number of a [`Said`]: never the same twice, whatever page it is on.
static SERIAL: AtomicU64 = AtomicU64::new(1);

/// Takes the message away after a while, unless another one came.
fn fade(task: honeypot_core::TaskId, tab: Tab, window: &mut Window, cx: &mut Context<Shell>) {
    fn state(page: Option<&mut Page>) -> Option<(u64, bool, bool)> {
        let said = page?.paper.said.as_ref()?;
        Some((said.serial, said.undone, said.undoing))
    }
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Some(start)) = this.update(cx, |shell, _| state(shell.thread.page_of(&task, &tab)))
        else {
            return;
        };
        cx.background_executor().timer(SAID).await;
        let _ = this.update(cx, |shell, cx| {
            let mut page = shell.thread.page_of(&task, &tab);
            if state(page.as_deref_mut()) == Some(start)
                && let Some(page) = page
            {
                page.paper.said = None;
                cx.notify();
            }
        });
    })
    .detach();
}

pub(super) fn undo(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let Some(said) = shell.thread.page_mut(tab).paper.said.as_mut() else {
        return;
    };
    if said.undoing || said.undone {
        return;
    }
    said.undoing = true;
    said.failed = None;
    cx.notify();
    let (made, serial) = (said.confirmed.made.clone(), said.serial);
    let (to, tab) = (task.clone(), tab.clone());
    spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.undo_reaction(&to, &made),
        move |shell, result, window, cx| {
            let failed = result.err().map(|error| not_sent(shell, error));
            let page = shell.thread.page_of(&task, &tab);
            let said = page.and_then(|page| page.paper.said.as_mut());
            // Another reaction took its place: this answer says nothing of it.
            let Some(said) = said.filter(|said| said.serial == serial) else {
                return cx.notify();
            };
            said.undoing = false;
            said.undone = failed.is_none();
            said.failed = failed;
            fade(task, tab, window, cx);
            cx.notify();
        },
    );
}

/// Goes to what the gesture made.
pub(super) fn see(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let Some(said) = shell.thread.page_mut(tab).paper.said.take() else {
        return;
    };
    match said.confirmed.place {
        See::Notes => document_notes::open(shell, cx),
        See::Conversation => {
            let agent = said.to.as_ref().and_then(|author| author.actor.agent());
            let place = agent.cloned().map_or(Tab::Home, Tab::Agent);
            open_tab(shell, place, cx);
        }
        See::Review => open_tab(shell, Tab::Home, cx),
        See::Points => super::open_points(shell, cx),
    }
}

/// Picks these words and brings them on screen, without the menu. `false`: they are not drawn yet.
pub(super) fn pick(
    shell: &mut Shell,
    tab: &Tab,
    passage_with: &str,
    cx: &mut Context<Shell>,
) -> bool {
    let page = shell.thread.page_mut(tab);
    let paper = &mut page.paper;
    let Some(sheet) = &paper.sheet else {
        return false;
    };
    let found = (sheet.blocks.iter().enumerate())
        .find_map(|(ix, block)| Some((ix, block.text.find(passage_with)?)));
    let Some((block, start)) = found else {
        return false;
    };
    let view = sheet.views[block].read(cx);
    if view.rendered_text().as_str().is_empty() || view.bounds().size.height == px(0.) {
        return false;
    }
    let height = view.bounds().size.height;
    // Low enough for what opens above it.
    let area = page.scroll.bounds();
    let mut offset = page.scroll.offset();
    offset.y -= view.bounds().top() - area.top() - area.size.height * 0.6;
    offset.y = offset.y.clamp(-page.scroll.max_offset().y, px(0.));
    page.scroll.set_offset(offset);
    paper.passage.picked = Some(Picked {
        quote: passage_with.to_owned(),
        ranges: vec![(block, start..start + passage_with.len())],
        top: px(0.),
        bottom: height,
        left: px(0.),
        walk: Some((block, 0)),
    });
    cx.notify();
    true
}

/// A passage picked and its menu open (`--screen document-passage`), then a question being
/// written (`--screen document-write`).
pub(super) fn demo(
    shell: &mut Shell,
    tab: &Tab,
    passage_with: &str,
    words: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    if !pick(shell, tab, passage_with, cx) {
        return false;
    }
    passage(shell, tab).step = Some(Step::Menu);
    if let Some(words) = words {
        write(shell, tab, ReactionKind::Ask, window, cx);
        if let Some(field) = passage(shell, tab).words.clone() {
            field.update(cx, |field, cx| {
                field.set_value(words.to_owned(), window, cx);
            });
        }
    }
    cx.notify();
    true
}
