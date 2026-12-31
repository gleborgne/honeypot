//! What the tab of a document keeps: its versions, the one on screen, the one it is compared with,
//! the words being written about it, and the passages of its text.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::projection::ResultTarget;

use super::document_answers::Answering;
use super::document_passage::{Passage, Said};
use super::document_remarks::{self, Remarks};
use crate::app::Shell;
use crate::screens::cut_notice;
use crate::screens::description::spawn_on;
use honeypot_client::board::DocumentDetail;
use honeypot_client::{ClientResult, DocumentVersion};
use honeypot_core::Actor;
use honeypot_view::documents::{
    Block, Compared, OutlineTitle, Tracking, blocks, compare, link_passages, outline, untitled,
};
use honeypot_view::tabs::Tab;

/// The tab of a document.
#[derive(Default)]
pub struct Paper {
    /// The last one first.
    pub(super) versions: Vec<DocumentVersion>,
    /// Files of code written after the last version.
    pub(super) stale: Option<u32>,
    /// The version on screen; `None`: the last one, whatever arrives.
    pub(super) shown: Option<u32>,
    /// That version, when it is not the last one.
    pub(super) old: Option<DocumentDetail>,
    /// Compared with this version.
    pub(super) compare: Option<u32>,
    /// The texts of the versions a comparison needs.
    texts: HashMap<u32, String>,
    /// The comparisons made, by version before and after: a version never changes.
    compared: HashMap<(u32, u32), Compared>,
    /// The version the human had read before they opened this one.
    pub(super) since: Option<u32>,
    /// The last version this tab got.
    seen: Option<u32>,
    /// The service does not know yet that the human reads the last version.
    unmarked: bool,
    /// It could not be told: not again before this time.
    told_later: Option<Instant>,
    pub(super) sheet: Option<Sheet>,
    pub(super) passage: Passage,
    /// What a gesture just did, over the page.
    pub(super) said: Option<Said>,
    /// The remarks that wait to be sent.
    pub(super) remarks: Remarks,
    /// The answers being given, by question.
    pub(super) answers: HashMap<String, Answering>,
    /// The unchanged parts of a comparison, unfolded.
    pub(super) unfolded: HashSet<usize>,
    pub(super) tracking: Tracking,
    /// The keyboard walks the text with it.
    pub(super) focus: Option<FocusHandle>,
    pub(super) menu: Option<crate::screens::menu_keys::MenuFocus>,
    /// The menu opened last: its button takes the keyboard back.
    pub(super) menu_last: Option<crate::screens::pickers::Menu>,
    /// Where the titles and the points were at the last draw.
    places: Places,
    /// The place to scroll to, and how many draws it may still be waited for.
    going: Option<(String, u8)>,
    /// Something is written and not sent, as of the last draw: the tab may close, not the words.
    pub(super) written: bool,
}

type Places = Rc<RefCell<HashMap<String, Bounds<Pixels>>>>;

/// Time before a reading the service did not hear of is told again.
const TELL_AGAIN: Duration = Duration::from_secs(20);

/// Room above the place the page scrolls to.
const ABOVE: f32 = 16.;

/// The text on screen, passage by passage.
pub struct Sheet {
    /// The version, then how many points and documents its links know.
    key: (u32, usize, usize),
    pub(super) blocks: Vec<Block>,
    /// One for each block.
    pub(super) views: Vec<Entity<TextViewState>>,
    pub(super) outline: Vec<OutlineTitle>,
}

impl Paper {
    /// A version the human had not on screen arrived.
    fn arrived(&mut self, detail: &DocumentDetail) {
        let summary = &detail.summary;
        let version = summary.version;
        if self.seen == Some(version) {
            return;
        }
        let mine = matches!(summary.updated_by.actor, Actor::Human);
        let read = self.seen.or(summary.read_version);
        self.since = read.filter(|read| *read < version && !mine);
        self.seen = Some(version);
        self.unmarked = summary.read_version != Some(version);
    }

    /// The human goes to another task: read again when they come back. Their words stay.
    pub(super) fn leave(&mut self) {
        *self = Self {
            shown: self.shown,
            compare: self.compare,
            tracking: self.tracking,
            answers: std::mem::take(&mut self.answers),
            passage: self.passage.left(),
            remarks: self.remarks.left(),
            written: self.written,
            ..Self::default()
        };
    }

    /// Something is written there and not sent.
    pub(super) fn has_words(&self, cx: &App) -> bool {
        self.passage.has_words(cx)
            || self.remarks.has_words(cx)
            || self.answers.values().any(|answer| answer.has_words(cx))
    }

    /// Only the versions and the comparisons the page needs now: the others are read again.
    fn tidy(&mut self) {
        let needed = [self.since, self.seen, self.compare, self.shown];
        self.texts
            .retain(|version, _| needed.contains(&Some(*version)));
        let texts = &self.texts;
        (self.compared)
            .retain(|(one, other), _| texts.contains_key(one) && texts.contains_key(other));
    }

    /// The comparison of two versions; `None` while one of them has not arrived.
    fn comparison(&mut self, one: u32, other: u32) -> Option<&Compared> {
        let pair = (one.min(other), one.max(other));
        if !self.compared.contains_key(&pair) {
            let compared = compare(self.texts.get(&pair.0)?, self.texts.get(&pair.1)?);
            self.compared.insert(pair, compared);
        }
        self.compared.get(&pair)
    }

    /// What changed since the last reading.
    pub(super) fn since_read(&self) -> Option<&Compared> {
        self.compared.get(&(self.since?, self.seen?))
    }

    /// The comparison on screen; `None` while it is not ready.
    pub(super) fn compared(&self) -> Option<&Compared> {
        let (with, shown) = (self.compare?, self.on_screen()?);
        self.compared.get(&(with.min(shown), with.max(shown)))
    }

    /// The number of the version on screen.
    pub(super) fn on_screen(&self) -> Option<u32> {
        self.shown.or(self.seen)
    }

    /// Scrolls to a place [`marked`] with this name, at the next draws.
    pub(super) fn go_to(&mut self, place: String) {
        self.places.borrow_mut().remove(&place);
        self.going = Some((place, 30));
    }

    /// The last of these places the reader went past.
    pub(super) fn passed(&self, places: &[String], line: Pixels) -> Option<usize> {
        let known = self.places.borrow();
        places.iter().rposition(|place| {
            known
                .get(place)
                .is_some_and(|bounds| bounds.top() <= line + px(ABOVE + 8.))
        })
    }

    pub(super) fn show(&mut self, version: u32) {
        self.shown = (self.seen != Some(version)).then_some(version);
        if self.compare == Some(version) {
            self.compare = None;
        }
        self.unfolded.clear();
        self.passage.drop_selection();
    }

    pub(super) fn compare_with(&mut self, version: Option<u32>) {
        self.compare = version.filter(|version| self.on_screen() != Some(*version));
        self.unfolded.clear();
        self.passage.drop_selection();
    }
}

/// Reads a document and what is around it, through the cache.
pub(super) fn read(shell: &mut Shell, task: &TaskId, tab: &Tab, name: &str) {
    let client = Arc::clone(&shell.store.at(task).client);
    let detail = shell.store.keep(client.document(task, name));
    // A service older than the versions does not know these routes: nothing to say about it.
    let versions = client.document_versions(task, name).ok();
    let target = ResultTarget {
        task: task.clone(),
        execution: None,
        version: None,
    };
    let result = client.result(&target).ok();
    document_remarks::read(shell, task, tab, name);
    let page = shell.thread.page_mut(tab);
    let paper = &mut page.paper;
    if let Some(detail) = detail {
        paper.arrived(&detail);
        paper.texts.insert(detail.summary.version, body(&detail));
        page.document = Some(detail);
    }
    if let Some(versions) = versions {
        paper.versions = versions;
    }
    if let Some(result) = result {
        let facts = result.facts;
        let same = (facts.document.as_ref()).is_some_and(|document| document.name == name);
        paper.stale = facts.stale.filter(|_| same);
    }
    if paper.shown == paper.seen {
        paper.shown = None;
    }
    let at = |version| -> ClientResult<DocumentDetail> { client.document_at(task, name, version) };
    let old = paper.shown.map(at);
    let wanted: Vec<u32> = [paper.compare, paper.since].into_iter().flatten().collect();
    let mut texts = Vec::new();
    for version in wanted {
        if !paper.texts.contains_key(&version)
            && let Ok(detail) = at(version)
        {
            texts.push((version, body(&detail)));
        }
    }
    let old = match old {
        Some(old) => shell.store.keep(old),
        None => None,
    };
    let paper = &mut shell.thread.page_mut(tab).paper;
    paper.texts.extend(texts);
    match (paper.shown, old) {
        (None, _) => paper.old = None,
        (Some(version), Some(old)) => {
            paper.texts.insert(version, body(&old));
            paper.old = Some(old);
        }
        // Still on its way.
        (Some(version), None) => {
            if (paper.old.as_ref()).is_some_and(|old| old.shown_version != version) {
                paper.old = None;
            }
        }
    }
    if let (Some(since), Some(seen)) = (paper.since, paper.seen) {
        paper.comparison(since, seen);
    }
    if let (Some(with), Some(shown)) = (paper.compare, paper.on_screen()) {
        paper.comparison(with, shown);
    }
    paper.tidy();
}

/// What two versions are compared on.
fn body(detail: &DocumentDetail) -> String {
    untitled(&detail.text, &detail.summary.title).to_owned()
}

/// The document on screen: the last version, or the older one the human opened.
pub(super) fn shown<'a>(shell: &'a Shell, tab: &Tab) -> Option<&'a DocumentDetail> {
    let page = shell.thread.page(tab);
    match page.paper.shown {
        Some(_) => page.paper.old.as_ref(),
        None => page.document.as_ref(),
    }
}

/// Before each draw: the passages follow the text, and the service learns what is read.
pub(super) fn settle(
    shell: &mut Shell,
    tab: &Tab,
    name: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    follow_text(shell, tab, name, cx);
    document_remarks::settle(shell, tab, window, cx);
    super::document_passage::settle(shell, tab, window, cx);
    go(shell, tab, window, cx);
    let cut = cut_notice::open_is_quiet(shell);
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let page = shell.thread.page(tab);
    let written = page.paper.has_words(cx);
    // The person edits another text: the version that just arrived is not on screen.
    let editing = page.draft.is_some();
    let paper = &mut shell.thread.page_mut(tab).paper;
    paper.written = written;
    if paper.unmarked
        && !editing
        && paper.shown.is_none()
        && paper.told_later.is_none_or(|at| at <= Instant::now())
        && !cut
        && window.is_window_active()
        && let Some(version) = paper.seen
    {
        paper.unmarked = false;
        let client = Arc::clone(&shell.store.at(&task).client);
        let name = name.to_owned();
        let (read, tab) = (task.clone(), tab.clone());
        spawn_on(
            client,
            window,
            cx,
            move |client| client.mark_read(&read, &name, version),
            move |shell, told, _, _| {
                let page = shell.thread.page_of(&task, &tab);
                if told.is_err()
                    && let Some(page) = page
                    && page.paper.seen == Some(version)
                {
                    page.paper.unmarked = true;
                    page.paper.told_later = Some(Instant::now() + TELL_AGAIN);
                }
            },
        );
    }
}

/// Notes where this part of the page is, under a name.
pub(super) fn marked(shell: &Shell, tab: &Tab, place: String) -> impl IntoElement + use<> {
    let places = Rc::clone(&shell.thread.page(tab).paper.places);
    let note = move |bounds, _: &mut Window, _: &mut App| {
        places.borrow_mut().insert(place, bounds);
    };
    canvas(note, |_, (), _, _| {}).absolute().inset_0()
}

/// Scrolls to the place asked for, once it was drawn.
pub(super) fn go(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    let Some((place, left)) = page.paper.going.take() else {
        return;
    };
    let known = page.paper.places.borrow().get(&place).copied();
    if let Some(bounds) = known {
        let mut offset = page.scroll.offset();
        offset.y -= bounds.top() - page.scroll.bounds().top() - px(ABOVE);
        offset.y = offset.y.clamp(-page.scroll.max_offset().y, px(0.));
        page.scroll.set_offset(offset);
    } else if left > 0 {
        page.paper.going = Some((place, left - 1));
        cx.on_next_frame(window, |_, _, cx| cx.notify());
    }
}

fn follow_text(shell: &mut Shell, tab: &Tab, name: &str, cx: &mut Context<Shell>) {
    let documents: Vec<&str> = (shell.thread.documents.iter())
        .map(|d| d.name.as_str())
        .collect();
    let Some(detail) = shown(shell, tab) else {
        return;
    };
    let key = (detail.shown_version, detail.items.len(), documents.len());
    let known = shell.thread.page(tab).paper.sheet.as_ref();
    if known.is_some_and(|sheet| sheet.key == key) {
        return;
    }
    let items: Vec<&str> = detail.items.iter().map(|i| i.id.as_str()).collect();
    let text = link_passages(&detail.text, name, &items, &documents);
    let cut = blocks(&text, &detail.summary.title);
    let paper = &mut shell.thread.page_mut(tab).paper;
    // A passage that did not change keeps its view: nothing blinks when a version arrives.
    let last = paper.sheet.take();
    let mut last: Vec<(String, Entity<TextViewState>)> = last
        .into_iter()
        .flat_map(|sheet| sheet.blocks.into_iter().map(|b| b.text).zip(sheet.views))
        .collect();
    let views = (cut.iter())
        .map(
            |block| match last.iter().position(|(text, _)| *text == block.text) {
                Some(at) => last.swap_remove(at).1,
                None => cx.new(|cx| TextViewState::markdown(&block.text, cx)),
            },
        )
        .collect();
    paper.passage.drop_selection();
    paper.remarks.text_changed();
    paper.sheet = Some(Sheet {
        key,
        outline: outline(&cut),
        blocks: cut,
        views,
    });
}
