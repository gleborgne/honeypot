//! What the page of an agent draws, top to bottom, once the folded parts are left out.

use std::collections::HashSet;

use super::talk::{Hit, Talk, Turn};
use super::work::Work;

/// A part of the page which folds, by its place in the journal. All are folded at first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fold {
    /// A long text.
    Text(u64),
    /// The steps of a turn which is over.
    Turn(u64),
    /// Tool calls in a row.
    Tools(u64),
    /// The detail of one tool call.
    Line(u64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Piece<'a> {
    /// The line over what came since the last visit.
    New,
    Ask(&'a Work),
    /// "Worked 9 min", over the steps of a turn which is over.
    Summary {
        turn: &'a Turn,
        open: bool,
    },
    Step(&'a Work),
    Answer {
        work: &'a Work,
        /// The end of the answer: what acts on the whole of it goes under.
        last: bool,
    },
}

impl Piece<'_> {
    /// Its name on the page, and the place of the last thing it says.
    fn span(&self) -> Option<(u64, u64)> {
        let of = |work: &Work| {
            let last = work.tools().last().map_or(work.seq(), |l| l.seq);
            (work.seq(), last)
        };
        match self {
            Self::New => None,
            Self::Ask(work) | Self::Step(work) | Self::Answer { work, .. } => Some(of(work)),
            Self::Summary { turn, .. } => {
                Some((turn.steps.first()?.seq(), of(turn.steps.last()?).1))
            }
        }
    }

    /// Does it hold the block of this place?
    pub fn holds(&self, seq: u64) -> bool {
        match self {
            Self::Summary { turn, .. } => turn.steps.iter().any(|w| w.seq() == seq),
            _ => self.span().is_some_and(|(name, _)| name == seq),
        }
    }
}

/// The pieces, each with the turn it belongs to. `seen`: the last place the human saw before this
/// visit.
pub fn pieces<'a>(
    talk: &'a Talk,
    opened: &HashSet<Fold>,
    seen: Option<u64>,
) -> Vec<(u64, Piece<'a>)> {
    let mut out = Vec::new();
    for turn in &talk.turns {
        let mut push = |piece| out.push((turn.seq, piece));
        if let Some(ask) = &turn.ask {
            push(Piece::Ask(ask));
        }
        let folds = turn.over && !turn.steps.is_empty();
        let open = opened.contains(&Fold::Turn(turn.seq));
        if folds {
            push(Piece::Summary { turn, open });
        }
        if !folds || open {
            // An open request shows as its card, at the end of the page.
            let shown = |w: &&Work| !matches!(w, Work::Permission { allowed: None, .. });
            turn.steps
                .iter()
                .filter(shown)
                .for_each(|w| push(Piece::Step(w)));
        }
        let said = |w: &Work| matches!(w, Work::Said { .. });
        let end = turn.answer.iter().rposition(said);
        for (n, work) in turn.answer.iter().enumerate() {
            let last = end == Some(n);
            push(Piece::Answer { work, last });
        }
    }
    if let Some(at) = seen.and_then(|seen| first_new(&out, seen)) {
        let turn = out[at].0;
        out.insert(at, (turn, Piece::New));
    }
    out
}

/// The first piece with something the human has not seen. What they wrote themselves is not new,
/// but it goes with its answer.
fn first_new(pieces: &[(u64, Piece<'_>)], seen: u64) -> Option<usize> {
    let after = |piece: &Piece<'_>| piece.span().is_some_and(|(_, last)| last > seen);
    let at = pieces
        .iter()
        .position(|(_, p)| after(p) && !matches!(p, Piece::Ask(Work::Human { .. })))?;
    let with_ask = at > 0 && matches!(pieces[at - 1].1, Piece::Ask(_)) && after(&pieces[at - 1].1);
    Some(if with_ask { at - 1 } else { at })
}

/// The folds to open to show a match of the search.
pub fn open_for(talk: &Talk, hit: Hit, opened: &mut HashSet<Fold>) {
    if let Some(turn) = talk.folded_in(hit.block) {
        opened.insert(Fold::Turn(turn));
    }
    match hit.line {
        Some(line) => opened.extend([Fold::Tools(hit.block), Fold::Line(line)]),
        None => {
            opened.insert(Fold::Text(hit.block));
        }
    }
}
