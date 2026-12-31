//! A suffix belongs to one agent tab. Keep the old contents until its replacement arrives.
use crate::app::Shell;
use gpui_kit::{Context, ScrollEvent, ScrollHandle, px};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{Piece, Talk, pieces};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const FIRST: usize = 30;
/// The page fills itself up to this many entries. More only comes when the reader asks: a turn of
/// a thousand actions is one folded line, and would bring the whole conversation at each opening.
const FILL: usize = 120;

#[derive(Default)]
pub(super) struct History {
    requested: usize,
    loaded: usize,
    count: usize,
    pub(super) older: bool,
    expanding: bool,
    /// The rows there were when the page last filled itself.
    filled: Option<usize>,
    /// The reader wants older messages: they are looked for until one shows.
    wanted: bool,
    /// The page is short, older messages exist, and they wait for the reader to ask.
    pub(super) waits: bool,
    pub(super) opened: Option<(u64, Instant)>,
    pub(super) painted: bool,
    pub(super) viewport: std::cell::RefCell<Viewport>,
}

impl History {
    pub(super) fn prepared(&mut self) {
        if self.expanding && self.loaded == self.requested {
            self.viewport.get_mut().shift = true;
            self.expanding = false;
        }
    }

    /// Whether a page of `rows` rows, too short to scroll, brings older messages now.
    fn fill(&mut self, rows: usize) -> bool {
        if self.loaded != self.requested {
            return false;
        }
        let grew = self.filled.is_none_or(|before| rows > before);
        let go = match self.wanted {
            true => !grew,
            false => grew && self.requested < FILL,
        };
        self.waits = !go;
        self.wanted &= go;
        if go {
            self.filled = Some(rows);
        }
        go && self.expand()
    }

    /// The reader asks for older messages, on a page of `rows` rows.
    fn want(&mut self, rows: usize) -> bool {
        let asked = self.expand();
        if asked {
            self.wanted = true;
            self.filled = Some(rows);
            self.waits = false;
        }
        asked
    }

    pub(super) fn expand(&mut self) -> bool {
        if !self.older || self.loaded != self.requested {
            return false;
        }
        self.waits = false;
        self.requested = self
            .loaded
            .saturating_mul(2)
            .max(self.count.saturating_add(FIRST));
        true
    }
}

/// Says whether something new came.
pub(super) fn fetch(shell: &mut Shell, tab: &Tab) -> bool {
    let Tab::Agent(agent) = tab else {
        return false;
    };
    let Some(task) = &shell.cockpit.selected else {
        return false;
    };
    let focused = shell.thread.tabs().active() == tab;
    let page = shell.thread.page_mut(tab);
    let h = &mut page.reading.history;
    if h.opened.is_none() && std::env::var_os("HONEYPOT_THREAD_TIMING").is_some() {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        h.opened = Some((NEXT.fetch_add(1, Ordering::Relaxed), Instant::now()));
        h.painted = false;
    }
    h.requested = h.requested.max(FIRST);
    let read =
        honeypot_client::cache::with_thread_priority(focused, h.opened.map(|(id, _)| id), || {
            shell.store.at(task).client.shared_recent_transcript(
                &agent.execution,
                &agent.agent,
                h.requested,
            )
        });
    if let Some(snapshot) = shell.store.keep(read) {
        h.loaded = h.requested;
        h.count = snapshot.entries.len();
        h.older = snapshot.has_older;
        if page
            .transcript
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &snapshot))
        {
            page.transcript = Some(snapshot);
            page.reading.changed();
            return true;
        }
    }
    false
}

// Keep overlap on both sides when crossing the edge of a window of variable-height rows.
const ROWS: usize = 48;
const MARGIN: usize = 12;
/// The reader is about to reach the first row. Less than `MARGIN`: what is brought puts them
/// further than that.
const NEAR: usize = 6;

/// What must come for the reader to go on.
#[derive(Debug, PartialEq, Eq)]
enum Need {
    /// Rows already read from the service.
    Rows,
    /// Older messages, above the ones on screen.
    Older,
    /// Older messages: these do not even fill the page, which cannot scroll.
    Fill,
}

#[derive(Default)]
pub(super) struct Viewport {
    first: usize,
    rows: Vec<Row>,
    header: usize,
    pub(super) later: bool,
    shift: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    New,
    Summary(u64),
    Block(u64),
}

fn row(piece: &Piece) -> Row {
    match piece {
        Piece::New => Row::New,
        Piece::Summary { turn, .. } => Row::Summary(turn.seq),
        Piece::Step(w) | Piece::Ask(w) | Piece::Answer { work: w, .. } => Row::Block(w.seq()),
    }
}

impl Viewport {
    /// `top`: the first item in sight; `left`: how far the end is; `reach`: how far the page
    /// scrolls. As the last draw left them.
    fn needs(&self, top: usize, left: f32, reach: f32, older: bool) -> Option<Need> {
        if self.rows.is_empty() {
            return None;
        }
        // At the end, the page follows the new words. Nothing comes before the reader goes up,
        // unless they cannot.
        if !self.later && left < 60. {
            return (older && self.first == 0 && reach < 60.).then_some(Need::Fill);
        }
        if top.saturating_sub(self.header) < NEAR {
            if self.first > 0 {
                return Some(Need::Rows);
            }
            if older {
                return Some(Need::Older);
            }
        }
        (self.later && left < 100.).then_some(Need::Rows)
    }

    /// The item `select` keeps in place: the first in sight that is a row.
    pub(super) fn anchor(&self, top: usize) -> usize {
        let last = self.rows.len().saturating_sub(1);
        top.saturating_sub(self.header).min(last) + self.header
    }

    pub(super) fn select(
        &mut self,
        pieces: &[(u64, Piece)],
        target: Option<usize>,
        scroll: &ScrollHandle,
        older: bool,
    ) -> (std::ops::Range<usize>, Option<usize>) {
        let last = pieces.len().saturating_sub(ROWS);
        let top = self.anchor(scroll.top_item()) - self.header;
        let at_end = !self.later && scroll.max_offset().y + scroll.offset().y < px(60.);
        let anchor = self
            .rows
            .get(top)
            .and_then(|key| pieces.iter().position(|(_, p)| row(p) == *key));
        let first = if let Some(ix) = target {
            ix.saturating_sub(MARGIN)
        } else if let Some(ix) = anchor
            && (self.shift || !at_end)
        {
            ix.saturating_sub(if self.shift { MARGIN } else { top })
        } else {
            last
        }
        .min(last);
        let header = usize::from(first > 0 || older);
        let range = first..pieces.len().min(first + ROWS);
        let restore = anchor
            .filter(|ix| {
                target.is_none()
                    && range.contains(ix)
                    && (self.shift || !at_end)
                    && *ix - first + header != top + self.header
            })
            .map(|ix| ix - first + header);
        self.first = first;
        self.shift = false;
        self.later = range.end < pieces.len();
        self.header = header;
        self.rows = pieces[range.clone()].iter().map(|(_, p)| row(p)).collect();
        (range, restore)
    }
}

/// Brings what comes next where the reader is, however they came there: the wheel, the bar, the
/// keys, the map. Called before each draw.
pub(super) fn follow_reader(shell: &mut Shell, tab: &Tab, talk: &Talk, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    let scroll = &page.scroll;
    if page.reading.only_pictures || scroll.bounds().size.height <= px(0.) {
        return;
    }
    let reach = f32::from(scroll.max_offset().y);
    let left = reach + f32::from(scroll.offset().y);
    let top = scroll.top_item();
    let h = &mut page.reading.history;
    let need = h.viewport.get_mut().needs(top, left, reach, h.older);
    match need {
        None => return,
        Some(Need::Rows) => {
            h.viewport.get_mut().shift = true;
            return;
        }
        Some(Need::Fill) => {
            if page.reading.is_preparing() {
                return;
            }
            let reading = &page.reading;
            let rows = pieces(talk, &reading.opened, reading.since).len();
            let h = &mut page.reading.history;
            // How far the page scrolls is known once these rows are drawn.
            if h.viewport.get_mut().rows.len() != rows.min(ROWS) {
                cx.notify();
                return;
            }
            if !h.fill(rows) {
                return;
            }
            h.expanding = false;
        }
        Some(Need::Older) => {
            if !h.expand() {
                return;
            }
            h.expanding = true;
        }
    }
    fetch(shell, tab);
    cx.notify();
}

pub(super) fn advance(shell: &mut Shell, tab: &Tab, back: bool, cx: &mut Context<Shell>) {
    let h = &mut shell.thread.page_mut(tab).reading.history;
    let v = h.viewport.get_mut();
    if back && v.first == 0 {
        let rows = v.rows.len();
        if h.want(rows) {
            h.expanding = true;
            fetch(shell, tab);
        }
    } else if back || v.later {
        v.shift = true;
    }
    cx.notify();
}

pub(super) fn scroll(shell: &mut Shell, tab: &Tab, event: &ScrollEvent, cx: &mut Context<Shell>) {
    let page = shell.thread.page(tab);
    if page.reading.only_pictures {
        return;
    }
    let delta = event.delta.pixel_delta(px(20.)).y;
    let handle = &page.scroll;
    if delta > px(0.) && handle.offset().y + delta >= px(-100.) {
        advance(shell, tab, true, cx);
    } else if delta < px(0.) && handle.max_offset().y + handle.offset().y + delta <= px(100.) {
        advance(shell, tab, false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prepend_keeps_the_same_block_and_a_jump_keeps_the_window_bounded() {
        use honeypot_view::thread::Work;
        let blocks: Vec<_> = (0..200)
            .map(|seq| Work::Error {
                seq,
                text: String::new(),
            })
            .collect();
        let pieces: Vec<_> = blocks.iter().map(|w| (w.seq(), Piece::Step(w))).collect();
        let scroll = ScrollHandle::default();
        let mut v = Viewport::default();
        assert_eq!(v.select(&pieces[170..], None, &scroll, true).0, 0..30);
        v.shift = true;
        let (range, restore) = v.select(&pieces, None, &scroll, false);
        assert_eq!(range.len(), ROWS);
        assert_eq!(range.start + restore.unwrap() - v.header, 170);
        let (range, _) = v.select(&pieces, Some(8), &scroll, false);
        assert!(range.contains(&8) && v.later && range.len() == ROWS);
    }

    #[test]
    fn older_messages_come_before_the_reader_reaches_the_first_one() {
        let mut v = Viewport {
            rows: vec![Row::New; 30],
            header: 1,
            ..Default::default()
        };
        assert_eq!(v.needs(25, 0., 900., true), None, "reads the end");
        assert_eq!(v.needs(0, 0., 0., true), Some(Need::Fill));
        assert_eq!(v.needs(0, 0., 0., false), None);
        assert_eq!(v.needs(12, 500., 900., true), None);
        assert_eq!(v.needs(5, 700., 900., true), Some(Need::Older));
        assert_eq!(v.needs(5, 700., 900., false), None, "all is there");
        v.first = 40;
        assert_eq!(v.needs(5, 700., 900., true), Some(Need::Rows));
        assert_eq!(v.needs(MARGIN + 1, 700., 900., true), None);
        v.later = true;
        assert_eq!(v.needs(25, 50., 900., true), Some(Need::Rows));
    }

    #[test]
    fn a_page_of_folded_turns_does_not_bring_the_whole_conversation() {
        let mut h = History {
            requested: FIRST,
            loaded: FIRST,
            count: FIRST,
            older: true,
            ..Default::default()
        };
        let arrive = |h: &mut History| {
            h.loaded = h.requested;
            h.count = h.requested;
        };
        // Two rows whatever comes: one look further, then the page waits for the reader.
        assert!(h.fill(2));
        assert!(!h.fill(2), "one at a time");
        arrive(&mut h);
        assert!(!h.fill(2));
        assert!(h.waits);
        assert_eq!(h.requested, 60);
        // New messages add rows: still bounded.
        assert!(h.fill(3));
        arrive(&mut h);
        assert!(!h.fill(4));
        assert_eq!(h.requested, FILL);
        // The reader asks: it goes on until something shows, then waits again.
        assert!(h.want(4));
        assert!(!h.waits);
        arrive(&mut h);
        assert!(h.fill(4));
        arrive(&mut h);
        assert!(!h.fill(5));
        assert!(h.waits);
        assert_eq!(h.requested, 480);
    }

    #[test]
    fn one_expansion_at_a_time_past_an_extended_turn() {
        let mut h = History {
            requested: FIRST,
            loaded: FIRST,
            count: 150,
            older: true,
            ..Default::default()
        };
        assert!(h.expand());
        assert_eq!(h.requested, 180);
        assert!(!h.expand());
        h.loaded = h.requested;
        assert!(h.expand());
        assert_eq!(h.requested, 360);
        h.loaded = h.requested;
        h.older = false;
        assert!(!h.expand());
    }
}
