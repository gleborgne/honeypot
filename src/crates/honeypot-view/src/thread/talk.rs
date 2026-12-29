//! The conversation with one agent, cut in turns: what was asked, the work, the answer. A turn
//! which is over folds in one line; the map and the search find their way from here.

use honeypot_core::SessionSettings;
use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_i18n::{trf, trn};
use jiff::Timestamp;

use super::background::BackgroundLine;
use super::one_line;
use super::session::{Note, settings_change};
use super::tool_line::{Outcome, Picture, ToolLine, failures};
use super::work::{Work, block};
use crate::accounts;
use crate::viewmodel::{self, ImageRef};

#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Place of its first block: its name on the page.
    pub seq: u64,
    pub at: Timestamp,
    /// `None`: the agent started by itself.
    pub ask: Option<Work>,
    /// What it did on the way.
    pub steps: Vec<Work>,
    /// What it says at the end; empty while it works.
    pub answer: Vec<Work>,
    pub over: bool,
    /// Time at work, without the waits between two parts of the turn.
    pub seconds: u64,
}

/// A file the agent wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    pub path: String,
    pub added: u32,
    pub removed: u32,
}

/// One line of the map.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub seq: u64,
    pub at: Timestamp,
    /// The question; `None`: an order of another agent, or a start by itself.
    pub title: Option<String>,
    /// The answer; `None`: not yet.
    pub text: Option<String>,
}

/// The turns shown with turn `at` of `len`: one before and three after, more of one side when
/// the other has none left.
pub fn neighbours(len: usize, at: usize) -> std::ops::Range<usize> {
    const SHOWN: usize = 5;
    let start = at.saturating_sub(1).min(len.saturating_sub(SHOWN));
    start..(start + SHOWN).min(len)
}

/// The pictures of one block, for the "pictures only" view.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown<'a> {
    pub seq: u64,
    pub at: Timestamp,
    pub sent: &'a [ImageRef],
    pub made: Vec<(&'a ToolLine, usize, &'a Picture)>,
    /// In the answer of the agent.
    pub drawn: &'a [ImageRef],
}

/// A match of the search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    /// The block, by its place in the journal.
    pub block: u64,
    /// The tool call in it.
    pub line: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Talk {
    pub turns: Vec<Turn>,
    /// Messages the agent has not read yet.
    pub waiting: Vec<Work>,
    /// Place of the last entry.
    pub last: u64,
    /// The agent works now.
    pub working: bool,
}

/// `working`: the agent works now, so its last turn is not over. `roots`: the folders it works in.
pub fn talk(entries: &[TranscriptEntry], roots: &[String], working: bool) -> Talk {
    let (order, waiting) = read_and_waiting(entries);
    let mut talk = Talk {
        waiting: waiting.iter().filter_map(|e| block(e, roots)).collect(),
        last: entries.iter().map(|e| e.seq).max().unwrap_or(0),
        working,
        ..Talk::default()
    };
    // Start of the part being read, and the last sign of life in it.
    let mut part: Option<(Timestamp, Timestamp)> = None;
    // When the part before ended: a message that waited is older than the turn it opens.
    let mut before: Option<Timestamp> = None;
    let mut ordered = false;
    let mut settings = SessionSettings::default();
    let mut accounts = accounts::Changes::default();
    for entry in order {
        let start = before.map_or(entry.ts, |before| before.max(entry.ts));
        before = Some(start);
        if entry.item == TranscriptItem::TurnCompleted {
            if let Some(turn) = talk.turns.last_mut() {
                turn.over = true;
                close_part(turn, &mut part, entry.ts);
            }
            continue;
        }
        let found = match &entry.item {
            TranscriptItem::SettingsChanged { settings: new } => {
                let change = settings_change(&settings, new);
                settings = new.clone();
                change.map(|change| Work::Note {
                    seq: entry.seq,
                    at: entry.ts,
                    note: Note::Settings(change),
                })
            }
            TranscriptItem::SessionStarted { .. } => accounts.note(entry).map(|text| Work::Note {
                seq: entry.seq,
                at: entry.ts,
                note: Note::Account(text),
            }),
            _ => block(entry, roots),
        };
        let Some(mut found) = found else {
            continue;
        };
        if let Work::Order { first, .. } = &mut found {
            *first = !std::mem::replace(&mut ordered, true);
        }
        let asks = found.is_ask();
        if asks || talk.turns.is_empty() {
            if let (Some(turn), Some((_, last))) = (talk.turns.last_mut(), part) {
                close_part(turn, &mut part, last);
            }
            talk.turns.push(Turn {
                seq: entry.seq,
                at: start,
                ask: None,
                steps: Vec::new(),
                answer: Vec::new(),
                over: false,
                seconds: 0,
            });
        }
        let Some(turn) = talk.turns.last_mut() else {
            continue;
        };
        turn.over = false;
        let ended = match &entry.item {
            TranscriptItem::ToolCall { ended_at, .. } => ended_at.unwrap_or(entry.ts),
            _ => start,
        };
        part = Some(part.map_or((start, ended), |(start, last)| (start, last.max(ended))));
        if asks {
            turn.ask = Some(found);
            continue;
        }
        match (turn.steps.last_mut(), found) {
            (Some(Work::Tools { lines, .. }), Work::Tools { lines: more, .. }) => {
                lines.extend(more);
            }
            (_, found) => turn.steps.push(found),
        }
        if entry.item == TranscriptItem::TurnStopped {
            close_part(turn, &mut part, entry.ts);
        }
    }
    if let (Some(turn), Some((_, last))) = (talk.turns.last_mut(), part) {
        close_part(turn, &mut part, last);
    }
    let count = talk.turns.len();
    for (n, turn) in talk.turns.iter_mut().enumerate() {
        turn.over = n + 1 < count || !working;
        if turn.over {
            split_answer(turn);
        }
    }
    talk
}

fn close_part(turn: &mut Turn, part: &mut Option<(Timestamp, Timestamp)>, end: Timestamp) {
    if let Some((start, _)) = part.take() {
        turn.seconds += viewmodel::seconds_since(start, end);
    }
}

/// What the agent read or did, in order, and apart the messages which still wait.
fn read_and_waiting(entries: &[TranscriptEntry]) -> (Vec<&TranscriptEntry>, Vec<&TranscriptEntry>) {
    entries.iter().partition(|entry| {
        !matches!(
            entry.item,
            TranscriptItem::HumanMessage {
                delivered: false,
                ..
            }
        )
    })
}

/// The last words of a turn stay in view, with the errors and the notes around them; the rest
/// folds. Without any tool there is nothing to fold. What a folded tool drew shows with the answer.
fn split_answer(turn: &mut Turn) {
    let mut from = turn.steps.len();
    let mut said = false;
    while let Some(block) = from.checked_sub(1).map(|ix| &turn.steps[ix]) {
        match block {
            Work::Said { .. } if !said => said = true,
            Work::Drawn { .. } | Work::Error { .. } | Work::Note { .. } => {}
            // Started with the last words, and not among the work before them.
            Work::Background { .. } if !said => {}
            _ => break,
        }
        from -= 1;
    }
    if turn.steps[..from].iter().all(|w| w.tools().is_empty()) {
        from = 0;
    }
    turn.answer = turn.steps.split_off(from);
    let lines = turn.steps.iter().flat_map(Work::tools);
    let drawn: Vec<Work> = lines.filter_map(drawn_by).collect();
    turn.answer.splice(0..0, drawn);
}

/// The pictures a tool drew, as a part of the answer.
fn drawn_by(line: &ToolLine) -> Option<Work> {
    let stored = |picture: &Picture| match picture {
        Picture::Stored(image) => Some(image.clone()),
        Picture::Inline { .. } => None,
    };
    let images: Vec<ImageRef> = line.pictures.iter().filter_map(stored).collect();
    (line.draws && !images.is_empty()).then_some(Work::Drawn {
        seq: line.seq,
        at: line.at,
        images,
        again: true,
    })
}

impl Turn {
    pub fn tools(&self) -> impl Iterator<Item = &ToolLine> {
        self.steps.iter().chain(&self.answer).flat_map(Work::tools)
    }

    /// "Worked 9 min" and "5 actions, 2 pictures, 1 failed".
    pub fn summary(&self) -> (String, String) {
        let tools: Vec<&ToolLine> = self.tools().collect();
        let drawn = |w: &Work| match w {
            Work::Drawn {
                images,
                again: false,
                ..
            } => images.len(),
            _ => 0,
        };
        let answered: usize = self.steps.iter().chain(&self.answer).map(drawn).sum();
        let pictures = tools.iter().map(|l| l.pictures.len()).sum::<usize>() + answered;
        let failed: usize = tools
            .iter()
            .map(|l| failures(std::slice::from_ref(*l)))
            .sum();
        let counts = [
            (tools.len(), "ui.talk.turn.actions"),
            (pictures, "ui.talk.turn.pictures"),
            (failed, "ui.talk.turn.failed"),
        ];
        let detail = counts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, key)| trn(key, *n))
            .collect::<Vec<_>>()
            .join(", ");
        let time = viewmodel::format_span(self.seconds.max(1));
        (trf("ui.talk.turn.worked", &[("time", time)]), detail)
    }

    /// The files it wrote, in the order of the first change.
    pub fn files(&self) -> Vec<WrittenFile> {
        let mut files: Vec<WrittenFile> = Vec::new();
        for line in self.tools().filter(|l| l.outcome == Outcome::Done) {
            let Some(path) = &line.wrote else { continue };
            let file = match files.iter().position(|f| f.path == *path) {
                Some(ix) => &mut files[ix],
                None => {
                    files.push(WrittenFile {
                        path: path.clone(),
                        added: 0,
                        removed: 0,
                    });
                    files.last_mut().expect("just added")
                }
            };
            file.added += line.added;
            file.removed += line.removed;
        }
        files
    }

    /// The call which has no result yet, while the turn runs.
    pub fn running(&self) -> Option<&ToolLine> {
        self.last_step()?
            .tools()
            .iter()
            .rev()
            .find(|l| !self.over && l.outcome == Outcome::Pending)
    }

    /// What the agent did last; a note is not its work, and a background command goes on alone.
    fn last_step(&self) -> Option<&Work> {
        let note = |w: &&Work| matches!(w, Work::Note { .. } | Work::Background { .. });
        self.steps.iter().rev().find(|w| !note(w))
    }

    /// The last sign of life of the turn.
    pub fn last_sign(&self) -> Timestamp {
        let step = self.last_step().map(|w| match w {
            Work::Said { at, .. } | Work::Drawn { at, .. } => *at,
            Work::Tools { lines, .. } => lines.last().map_or(self.at, |l| {
                l.at + jiff::SignedDuration::from_secs(l.seconds.unwrap_or(0) as i64)
            }),
            _ => self.at,
        });
        let commands = self.steps.iter().filter_map(|w| match w {
            Work::Background { line, .. } => line.ended_at,
            _ => None,
        });
        commands.fold(step.unwrap_or(self.at), Timestamp::max)
    }

    fn mark(&self) -> Mark {
        let said = |w: &Work| match w {
            Work::Said { text, .. } => Some(short(text)),
            _ => None,
        };
        Mark {
            seq: self.seq,
            at: self.at,
            title: match &self.ask {
                Some(Work::Human { text, .. }) if !text.is_empty() => Some(short(text)),
                _ => None,
            },
            text: self.answer.iter().rev().find_map(said),
        }
    }
}

/// The first line of a text without its Markdown signs, for one or two lines of the map.
fn short(text: &str) -> String {
    let line = one_line(text);
    let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
    line.replace(['`', '*'], "").chars().take(160).collect()
}

impl Talk {
    /// The logbook records the time of the original journal entry, even for a shortened quote.
    pub fn quoted_message(&self, time: Timestamp) -> Option<Hit> {
        self.blocks()
            .filter_map(|work| match work {
                Work::Said { seq, at, .. } if *at == time => Some(Hit {
                    block: *seq,
                    line: None,
                }),
                _ => None,
            })
            .last()
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty() && self.waiting.is_empty()
    }

    /// The background commands which run, oldest first.
    pub fn background(&self) -> Vec<&BackgroundLine> {
        self.blocks()
            .filter_map(|w| match w {
                Work::Background { line, .. } if line.runs(self.working) => Some(line),
                _ => None,
            })
            .collect()
    }

    /// Since when the agent only waits for its background commands; `None`: it does something.
    pub fn waits_since(&self) -> Option<Timestamp> {
        let turn = self.turns.last()?;
        let spoke = matches!(turn.last_step(), Some(Work::Said { .. }));
        (spoke && !self.background().is_empty()).then(|| turn.last_sign())
    }

    pub fn marks(&self) -> Vec<Mark> {
        self.turns.iter().map(Turn::mark).collect()
    }

    /// Where these words are, oldest first.
    pub fn find(&self, words: &str) -> Vec<Hit> {
        let needle = words.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.blocks().flat_map(|w| w.hits(&needle)).collect()
    }

    fn blocks(&self) -> impl Iterator<Item = &Work> {
        self.turns
            .iter()
            .flat_map(|t| t.ask.iter().chain(&t.steps).chain(&t.answer))
    }

    /// The turn whose folded part holds this block.
    pub fn folded_in(&self, seq: u64) -> Option<u64> {
        self.turns
            .iter()
            .find(|t| t.over && t.steps.iter().any(|w| w.seq() == seq))
            .map(|t| t.seq)
    }

    /// The last turn which wrote files, and them.
    pub fn last_files(&self) -> Option<(u64, Vec<WrittenFile>)> {
        let turn = self.turns.last()?;
        let files = turn.files();
        (!files.is_empty()).then_some((turn.seq, files))
    }

    pub fn pictures(&self) -> Vec<Shown<'_>> {
        self.blocks()
            .filter_map(|w| {
                let shown = match w {
                    Work::Human {
                        seq, at, images, ..
                    } => Shown {
                        seq: *seq,
                        at: *at,
                        sent: images,
                        made: Vec::new(),
                        drawn: &[],
                    },
                    Work::Drawn {
                        seq,
                        at,
                        images,
                        again: false,
                    } => Shown {
                        seq: *seq,
                        at: *at,
                        sent: &[],
                        made: Vec::new(),
                        drawn: images,
                    },
                    Work::Tools { seq, lines } => Shown {
                        seq: *seq,
                        at: lines.first()?.at,
                        sent: &[],
                        made: lines
                            .iter()
                            .flat_map(|l| {
                                l.pictures.iter().enumerate().map(move |(n, p)| (l, n, p))
                            })
                            .collect(),
                        drawn: &[],
                    },
                    _ => return None,
                };
                let empty =
                    shown.sent.is_empty() && shown.made.is_empty() && shown.drawn.is_empty();
                (!empty).then_some(shown)
            })
            .collect()
    }
}
