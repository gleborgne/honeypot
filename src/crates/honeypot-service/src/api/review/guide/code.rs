//! The code of each request: what changed between the snapshots of its rounds, and whether that
//! moved since the human agreed. A snapshot that is lost says so; nothing is shown in its place.

use std::collections::BTreeMap;

use honeypot_core::projection::{
    ExecutionState, MarkedAt, PointRound, PointSpan, TaskPoint, TaskRecord,
};
use honeypot_core::review_guide::{RequestCode, SinceAgreed, same_file};
use honeypot_core::{EditedFile, ExecutionId};
use honeypot_engine::marks::Place;
use honeypot_workspace::point_marks::{code_between, trees_of};

use super::{Compared, Trees};
use crate::core::Core;

/// Points whose code is read at the same time.
const AT_ONCE: usize = 8;

/// The runs whose agents worked on the points.
pub(super) struct Codes {
    pub run: Compared,
    /// The run and those below it, then the others the points name.
    order: Vec<ExecutionId>,
    states: BTreeMap<ExecutionId, (ExecutionState, Vec<Place>)>,
}

/// The code of a point.
#[derive(Default)]
pub(super) struct PointCode {
    /// Of its last round.
    pub last: Vec<RequestCode>,
    pub mixed_with: Vec<u64>,
    /// The files of all its rounds, with their repository.
    pub files: Vec<(String, EditedFile)>,
    /// Some of its files are not in [`Self::files`].
    unsure: bool,
}

#[derive(Default)]
struct RoundCode {
    repos: Vec<RequestCode>,
    mixed_with: Vec<u64>,
}

/// What became of the files of a point since the human agreed.
pub(super) struct Agreed {
    pub moved: SinceAgreed,
    /// Empty when it moved: nothing tells what changed.
    pub code: Vec<RequestCode>,
}

impl Agreed {
    pub fn same() -> Self {
        Self {
            moved: SinceAgreed::Same,
            code: Vec::new(),
        }
    }

    fn unknown() -> Self {
        Self {
            moved: SinceAgreed::Moved,
            code: Vec::new(),
        }
    }
}

impl Codes {
    pub fn new(
        core: &Core,
        record: &TaskRecord,
        id: &ExecutionId,
        run: Compared,
        state: &ExecutionState,
    ) -> Self {
        let mut order = vec![id.clone()];
        order.extend(record.runs_below(id).iter().map(|e| e.execution.clone()));
        for round in record.points.iter().flat_map(|p| &p.rounds) {
            for named in named(round) {
                if !order.contains(named) {
                    order.push(named.clone());
                }
            }
        }
        let mut states = BTreeMap::new();
        states.insert(id.clone(), (state.clone(), run.places.clone()));
        for other in &order[1..] {
            if let (Some(exec), Some(state)) = (core.exec_ref(other), core.exec_state(other)) {
                let places = Compared::new(other, &exec, &state).places;
                states.insert(other.clone(), (state, places));
            }
        }
        Self { run, order, states }
    }

    /// The code of each of these points. Several are read at once: every round starts a few Git
    /// processes, and a review of ten points would wait for a hundred of them one by one.
    pub fn of_points(&self, points: &[&TaskPoint]) -> Vec<PointCode> {
        let each = points.len().div_ceil(AT_ONCE).max(1);
        std::thread::scope(|scope| {
            let parts: Vec<_> = { points.chunks(each) }
                .map(|part| scope.spawn(|| part.iter().map(|p| self.of_point(p)).collect()))
                .collect();
            let codes = parts.into_iter().map(|part| {
                let read: Vec<PointCode> = part
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                read
            });
            codes.flatten().collect()
        })
    }

    fn of_point(&self, point: &TaskPoint) -> PointCode {
        let mut out = PointCode::default();
        for (number, round) in (1..).zip(&point.rounds) {
            let code = self.of_round(point.id, number, round);
            for repo in &code.repos {
                out.unsure |= repo.gone || repo.more_files > 0;
                let files = repo.files.iter();
                out.files
                    .extend(files.map(|file| (repo.repo.clone(), file.clone())));
            }
            // The last one that was answered: the one that waits shows nothing yet.
            out.last = code.repos;
            out.mixed_with = code.mixed_with;
        }
        out
    }

    fn of_round(&self, point: u64, number: u32, round: &PointRound) -> RoundCode {
        for run in named(round).chain(&self.order) {
            let Some((state, places)) = self.states.get(run) else {
                continue;
            };
            if let Some(span) = state.point_marks.span(point, number)
                && let (Some(start), Some(end)) = (&span.start, &span.end)
            {
                return RoundCode {
                    repos: self.between(state, places, span, (start, end)),
                    mixed_with: span.mixed_with.clone(),
                };
            }
        }
        let repos = match round.answer {
            // Its agent said that it was done, and nothing kept the code.
            Some(_) => self.run.places.iter().map(|p| gone(&p.repo)).collect(),
            None => Vec::new(),
        };
        RoundCode {
            repos,
            mixed_with: Vec::new(),
        }
    }

    fn between(
        &self,
        state: &ExecutionState,
        places: &[Place],
        span: &PointSpan,
        (start, end): (&MarkedAt, &MarkedAt),
    ) -> Vec<RequestCode> {
        let rev = |at: &MarkedAt, repo: &str| {
            let mark = at.repos.iter().find(|mark| mark.repo == repo);
            mark.map(|mark| mark.git_ref.clone())
        };
        let mut out = Vec::new();
        for place in places {
            // The run that is reviewed still has its folder; the snapshots are those of the
            // repository, wherever it is looked at from.
            let here = self.run.places.iter().find(|p| p.repo == place.repo);
            let workdir = &here.unwrap_or(place).workdir;
            let (from, to) = (rev(start, &place.repo), rev(end, &place.repo));
            let code = code_between(workdir, &place.repo, from.as_deref(), to.as_deref());
            let mut code = code.unwrap_or_else(|e| {
                tracing::warn!(repo = %place.repo, error = %e, "the code of a point is not read");
                gone(&place.repo)
            });
            if span.worktree.is_none() {
                let hand = state.gates.hand_edits.iter();
                let hand = hand.filter(|record| span.holds(record.seq));
                let hand: Vec<&EditedFile> = hand
                    .flat_map(|record| &record.edits.repos)
                    .filter(|repo| repo.repo == place.repo)
                    .flat_map(|repo| &repo.files)
                    .collect();
                code.files
                    .retain(|file| !hand.iter().any(|h| same_file(h, file)));
            }
            if code.gone || code.more_files > 0 || !code.files.is_empty() {
                out.push(code);
            }
        }
        out
    }
}

/// The runs a round names, the one that did the work first.
fn named(round: &PointRound) -> impl Iterator<Item = &ExecutionId> {
    let worker = round.worker.as_ref().map(|w| &w.execution);
    worker.into_iter().chain(&round.execution)
}

fn gone(repo: &str) -> RequestCode {
    RequestCode {
        repo: repo.to_owned(),
        gone: true,
        ..RequestCode::default()
    }
}

impl Trees {
    /// Whether the files of `code` are as they were in the revision `seen`.
    pub(super) fn since(&self, seen: Option<&str>, code: &PointCode) -> Agreed {
        let agreed = trees_of(seen.unwrap_or_default(), self.places.len());
        if agreed.is_empty() || self.now.len() != agreed.len() {
            return Agreed::unknown();
        }
        let mut moved = Vec::new();
        for ((place, then), now) in self.places.iter().zip(&agreed).zip(&self.now) {
            if then == now {
                continue;
            }
            let changed = code_between(&place.workdir, &place.repo, Some(then), Some(now));
            let Ok(mut changed) = changed else {
                return Agreed::unknown();
            };
            // Something changed, and nothing tells that it was not one of its files.
            if code.unsure || changed.gone || changed.more_files > 0 {
                return Agreed::unknown();
            }
            changed.files.retain(|file| {
                let mut linked = code.files.iter();
                linked.any(|(repo, f)| *repo == place.repo && same_file(f, file))
            });
            if !changed.files.is_empty() {
                moved.push(changed);
            }
        }
        match moved.is_empty() {
            true => Agreed::same(),
            false => Agreed {
                moved: SinceAgreed::Moved,
                code: moved,
            },
        }
    }
}
