//! What the page of an agent keeps while the human reads it: the conversation cut in turns, what
//! is unfolded, where to go next, the search.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use honeypot_core::AgentRef;

use super::state::Page;
use crate::app::Shell;
use crate::code_colors::CodeColors;
use crate::prefs;
use honeypot_client::{AgentTranscript, DiffLine};
use honeypot_ui::images;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Fold, Hit, Picture, Talk};

/// Up to this many entries, the first look at a conversation is not left to another thread.
const AT_ONCE: usize = 200;

/// Where the page scrolls at the next draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Jump {
    /// The block of this place in the journal.
    Block(u64),
    /// The line over what is new.
    New,
}

/// The pictures of the tools, by place of the call and rank in it. None: it cannot be read.
type Decoded = HashMap<(u64, usize), Option<Arc<Image>>>;

/// The search bar.
pub(super) struct Search {
    pub(super) input: Entity<InputState>,
    words: String,
    pub(super) hits: Vec<Hit>,
    /// The match shown, among `hits`.
    pub(super) at: usize,
}

#[derive(Default)]
pub(super) struct Reading {
    talk: Option<Rc<Talk>>,
    pub(super) history: super::history::History,
    pub(super) turns: HashMap<u64, usize>,
    preparing: Option<Task<()>>,
    dirty: bool,
    /// What the talk was cut with: the agent works, its folders.
    cut_with: (bool, Vec<String>),
    pub(super) opened: HashSet<Fold>,
    /// By place of the tool call. Behind a cell: filled while the page is drawn.
    colors: RefCell<HashMap<u64, Rc<CodeColors>>>,
    pictures: RefCell<Decoded>,
    pub(super) jump: Option<Jump>,
    /// Resolve a logbook citation once the transcript has loaded.
    pub(super) quote: Option<jiff::Timestamp>,
    /// The end is not followed at the next draw: something was unfolded above it.
    pub(super) hold: bool,
    pub(super) search: Option<Search>,
    pub(super) only_pictures: bool,
    /// The pointer on the map of the conversation.
    pub(super) peek: super::agent_map::Peek,
    /// The human has the page before their eyes.
    here: bool,
    /// The last place they had seen before this visit.
    pub(super) since: Option<u64>,
}

impl Reading {
    /// The conversation changed.
    pub(super) fn forget_talk(&mut self) {
        self.talk = None;
        self.preparing = None;
        self.history = Default::default();
    }

    /// What was read last is not cut in turns yet.
    pub(super) fn is_preparing(&self) -> bool {
        self.dirty || self.preparing.is_some()
    }

    pub(super) fn changed(&mut self) {
        self.dirty = true;
    }

    /// The human went to another tab or another task: what comes now is new to them.
    pub(super) fn leave(&mut self) {
        self.history.opened = None;
        self.quote = None;
        self.colors.get_mut().clear();
        self.pictures.get_mut().clear();
        self.here = false;
        self.since = None;
    }

    /// The human comes back after this place of the journal.
    pub(super) fn demo_since(&mut self, seen: Option<u64>) {
        self.here = true;
        self.since = seen;
        self.jump = Some(Jump::New);
    }

    pub(super) fn toggle(&mut self, fold: Fold) {
        if !self.opened.remove(&fold) {
            self.opened.insert(fold);
        }
        self.hold = true;
    }

    /// The colours of the changes of one tool call.
    pub(super) fn colors(&self, call: u64, path: &str, lines: &[DiffLine]) -> Rc<CodeColors> {
        let mut colors = self.colors.borrow_mut();
        let made = colors
            .entry(call)
            .or_insert_with(|| Rc::new(CodeColors::of_file(path, lines)));
        Rc::clone(made)
    }

    /// The picture `n` of a tool call, read once.
    pub(super) fn picture(
        &self,
        call: u64,
        n: usize,
        media_type: &str,
        picture: &Picture,
    ) -> Option<Arc<Image>> {
        let mut pictures = self.pictures.borrow_mut();
        let read = || {
            let format = images::format_of(media_type);
            Some(Arc::new(Image::from_bytes(format, picture.bytes()?)))
        };
        pictures.entry((call, n)).or_insert_with(read).clone()
    }

    fn find(&mut self) {
        if let (Some(search), Some(talk)) = (&mut self.search, &self.talk) {
            search.hits = talk.find(&search.words);
            search.at = search.at.min(search.hits.len().saturating_sub(1));
        }
    }

    pub(super) fn open_search(&mut self, input: Entity<InputState>) {
        self.search = Some(Search {
            input,
            words: String::new(),
            hits: Vec::new(),
            at: 0,
        });
    }

    /// The match the search shows.
    pub(super) fn hit(&self) -> Option<Hit> {
        let search = self.search.as_ref()?;
        search.hits.get(search.at).copied()
    }
}

impl Page {
    /// The conversation as it was just cut.
    fn shows(&mut self, (talk, turns): Cut) {
        let r = &mut self.reading;
        r.preparing = None;
        if !r.dirty {
            r.history.prepared();
        }
        r.turns = turns;
        r.talk = Some(Rc::new(talk));
        let hit = r.hit();
        r.find();
        if let Some(search) = &mut r.search
            && !search.words.is_empty()
        {
            search.at = hit
                .and_then(|h| search.hits.iter().position(|v| *v == h))
                .unwrap_or_else(|| search.hits.len().saturating_sub(1));
            if hit.is_none() {
                self.show_hit();
            }
        }
    }

    /// Looks for these words, and goes to the last place which has them: the end of a
    /// conversation is what the human was reading.
    pub(super) fn look_for(&mut self, words: String) {
        let Some(search) = &mut self.reading.search else {
            return;
        };
        if search.words == words {
            return;
        }
        search.words = words;
        search.at = usize::MAX;
        self.reading.find();
        self.show_hit();
    }

    /// The next match (`1`) or the one before (`-1`), round and round.
    pub(super) fn step_hit(&mut self, step: isize) {
        if let Some(search) = &mut self.reading.search
            && !search.hits.is_empty()
        {
            let count = search.hits.len() as isize;
            search.at = (search.at as isize + step).rem_euclid(count) as usize;
        }
        self.show_hit();
    }

    fn show_hit(&mut self) {
        let (Some(hit), Some(talk)) = (self.reading.hit(), self.reading.talk.clone()) else {
            return;
        };
        model::open_for(&talk, hit, &mut self.reading.opened);
        self.go_to(Jump::Block(hit.block));
    }

    pub(super) fn go_to(&mut self, jump: Jump) {
        self.reading.only_pictures = false;
        self.reading.jump = Some(jump);
    }
}

/// The conversation cut in turns, and where each turn is.
type Cut = (Talk, HashMap<u64, usize>);

fn cut(transcript: &AgentTranscript, roots: &[String], working: bool) -> Cut {
    let talk = model::talk(&transcript.entries, roots, working);
    let turns = talk.turns.iter().enumerate();
    let turns = turns.map(|(i, t)| (t.seq, i)).collect();
    (talk, turns)
}

/// The conversation of the tab, cut again only when something changed. `None`: not read yet.
pub(super) fn read(
    shell: &mut Shell,
    tab: &Tab,
    agent: &AgentRef,
    working: bool,
    roots: Vec<String>,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<Rc<Talk>> {
    let page = shell.thread.page_mut(tab);
    let reading = &mut page.reading;
    let cut_with = (working, roots);
    if reading.preparing.is_none()
        && (reading.dirty || reading.talk.is_none() || reading.cut_with != cut_with)
    {
        let transcript = page.transcript.clone()?;
        let tab = tab.clone();
        let task = shell.cockpit.selected.clone();
        reading.dirty = false;
        reading.cut_with = cut_with;
        let roots = reading.cut_with.1.clone();
        // The first look at a conversation shows at once: the end of it is quick to cut.
        if reading.talk.is_none() && transcript.entries.len() <= AT_ONCE {
            page.shows(cut(&transcript, &roots, working));
        } else {
            let build = cx
                .background_executor()
                .spawn(async move { cut(&transcript, &roots, working) });
            reading.preparing = Some(cx.spawn(async move |this, cx| {
                let made = build.await;
                let _ = this.update(cx, |shell, cx| {
                    if shell.cockpit.selected != task {
                        return;
                    }
                    shell.thread.page_mut(&tab).shows(made);
                    cx.notify();
                });
            }));
        }
    }
    let page = shell.thread.page_mut(tab);
    let reading = &mut page.reading;
    let talk = reading.talk.clone()?;
    let complete = !reading.dirty && reading.preparing.is_none();
    let wants_history =
        reading.only_pictures || reading.search.as_ref().is_some_and(|s| !s.words.is_empty());
    // The cache can still show the transcript from before the end of the batch.
    if complete
        && let Some(at) = reading.quote
        && page
            .transcript
            .as_ref()?
            .entries
            .last()
            .is_some_and(|entry| entry.ts >= at)
        && let Some(hit) = talk.quoted_message(at)
    {
        reading.quote = None;
        model::open_for(&talk, hit, &mut reading.opened);
        page.go_to(Jump::Block(hit.block));
    }
    mark_new(page, agent, talk.last, window.is_window_active());
    if complete && (wants_history || page.reading.quote.is_some()) && page.reading.history.expand()
    {
        super::history::fetch(shell, tab);
        cx.notify();
    }
    Some(talk)
}

/// Notes what the human has seen, and where the news start when they come back.
fn mark_new(page: &mut Page, agent: &AgentRef, last: u64, active: bool) {
    let arrives = active && !page.reading.here;
    page.reading.here = active;
    if !active {
        return;
    }
    let name = format!("{}/{}", agent.execution, agent.agent);
    let seen = prefs::last_seen(&name);
    if arrives && seen.is_some_and(|seen| seen < last) {
        page.reading.since = seen;
        page.reading.jump.get_or_insert(Jump::New);
    }
    if seen != Some(last) {
        prefs::set_last_seen(&name, last);
    }
}
