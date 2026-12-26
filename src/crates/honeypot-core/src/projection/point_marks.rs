//! The code around the points of a run: where each round started and ended, and which points
//! advanced together.

use serde::{Deserialize, Serialize};

use crate::event::{PointEdge, PointMark, RepoMark};

/// A snapshot and its line in the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkedAt {
    pub seq: u64,
    /// Empty: the code of that moment is gone.
    pub repos: Vec<RepoMark>,
}

/// One round of a point in this run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointSpan {
    pub point: u64,
    pub round: u32,
    /// `None`: the folder of the run.
    #[serde(default)]
    pub worktree: Option<String>,
    /// The other folders where an agent went on with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    elsewhere: Vec<Option<String>>,
    #[serde(default)]
    pub start: Option<MarkedAt>,
    #[serde(default)]
    pub end: Option<MarkedAt>,
    /// See [`PointMark::mixed_with`].
    #[serde(default)]
    pub mixed_with: Vec<u64>,
}

/// The last snapshot of a folder, whatever it was taken for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastMark {
    pub worktree: Option<String>,
    pub mark: MarkedAt,
}

/// See the module.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointMarks {
    pub spans: Vec<PointSpan>,
    last: Vec<LastMark>,
    /// The worktrees merged in the folder of the run, and when.
    merged: Vec<(u64, String)>,
}

impl PointSpan {
    /// Line numbers between which the point advanced. `None` while nothing says where it starts.
    fn between(&self) -> Option<(u64, u64)> {
        let start = self.start.as_ref()?.seq;
        Some((start, self.end.as_ref().map_or(u64::MAX, |end| end.seq)))
    }

    /// Whether something journaled at `seq` happened during the round.
    pub fn holds(&self, seq: u64) -> bool {
        self.between()
            .is_some_and(|(start, end)| start < seq && seq < end)
    }
}

impl PointMarks {
    /// Whether the folder of `span` holds all its work now. Not while a part of it is in another
    /// folder, `also` included, that did not come back with a merge: what the folder shows is
    /// the code of something else.
    pub fn is_whole(&self, span: &PointSpan, also: Option<&str>) -> bool {
        let since = span.start.as_ref().map_or(0, |start| start.seq);
        let came_back = |name: &str| {
            let mut merged = self.merged.iter();
            span.worktree.is_none() && merged.any(|(seq, tree)| *seq > since && tree == name)
        };
        let mut folders = (span.elsewhere.iter().map(Option::as_deref)).chain(also.map(Some));
        folders.all(|folder| folder == span.worktree.as_deref() || folder.is_some_and(came_back))
    }

    pub fn span(&self, point: u64, round: u32) -> Option<&PointSpan> {
        let mut spans = self.spans.iter();
        spans.find(|s| s.point == point && s.round == round)
    }

    /// The rounds of a point, oldest first.
    pub fn of(&self, point: u64) -> impl Iterator<Item = &PointSpan> {
        self.spans.iter().filter(move |s| s.point == point)
    }

    /// The last snapshot of a folder of the run.
    pub fn last(&self, worktree: Option<&str>) -> Option<&MarkedAt> {
        let mut last = self.last.iter();
        last.find(|l| l.worktree.as_deref() == worktree)
            .map(|l| &l.mark)
    }

    /// The other points that advanced in `worktree` since the line `start`, those of the
    /// worktrees merged there included.
    pub fn since(&self, point: u64, worktree: Option<&str>, start: u64) -> Vec<u64> {
        let merged = |span: &PointSpan| {
            let mut merged = self.merged.iter();
            worktree.is_none()
                && merged.any(|(seq, name)| *seq > start && span.worktree.as_ref() == Some(name))
        };
        let mut out = Vec::new();
        for span in self.spans.iter().filter(|s| s.point != point) {
            let meanwhile = span.worktree.as_deref() == worktree
                && span.between().is_some_and(|(_, end)| end > start);
            if (meanwhile || merged(span)) && !out.contains(&span.point) {
                out.push(span.point);
            }
        }
        out
    }

    /// The folder of the run is at the checkpoint of a step: just taken, or come back to.
    pub(super) fn checkpoint(&mut self, seq: u64, repo: &str, git_ref: &str) {
        let mark = RepoMark {
            repo: repo.to_owned(),
            git_ref: git_ref.to_owned(),
            head: None,
            branch: None,
        };
        self.snapshot(seq, None, &mark);
    }

    /// The whole folder was snapshotted.
    pub(super) fn whole(&mut self, seq: u64, worktree: Option<&str>, repos: &[RepoMark]) {
        for repo in repos {
            self.snapshot(seq, worktree, repo);
        }
    }

    /// One repository was: the others keep their last snapshot.
    fn snapshot(&mut self, seq: u64, worktree: Option<&str>, repo: &RepoMark) {
        let known = self
            .last
            .iter()
            .position(|l| l.worktree.as_deref() == worktree);
        let at = known.unwrap_or_else(|| {
            self.last.push(LastMark {
                worktree: worktree.map(str::to_owned),
                mark: MarkedAt {
                    seq,
                    repos: Vec::new(),
                },
            });
            self.last.len() - 1
        });
        let mark = &mut self.last[at].mark;
        mark.seq = seq;
        mark.repos.retain(|r| r.repo != repo.repo);
        mark.repos.push(repo.clone());
    }

    pub(super) fn merged(&mut self, seq: u64, worktree: &str) {
        self.merged.push((seq, worktree.to_owned()));
    }

    pub(super) fn marked(&mut self, seq: u64, mark: &PointMark) {
        let before = self.last(mark.worktree.as_deref()).map_or(0, |l| l.seq);
        let known = self
            .spans
            .iter()
            .position(|s| s.point == mark.point && s.round == mark.round);
        let at = known.unwrap_or_else(|| {
            self.spans.push(PointSpan {
                point: mark.point,
                round: mark.round,
                worktree: mark.worktree.clone(),
                elsewhere: Vec::new(),
                start: None,
                end: None,
                mixed_with: Vec::new(),
            });
            self.spans.len() - 1
        });
        let span = &mut self.spans[at];
        let here = MarkedAt {
            seq,
            repos: mark.repos.clone(),
        };
        match mark.edge {
            PointEdge::Start => {
                if mark.worktree != span.worktree && !span.elsewhere.contains(&mark.worktree) {
                    span.elsewhere.push(mark.worktree.clone());
                }
                span.start.get_or_insert(here);
            }
            PointEdge::End => {
                if span.start.is_none() {
                    span.start = Some(MarkedAt {
                        seq: before,
                        repos: mark.from.clone(),
                    });
                }
                span.end = Some(here);
                span.mixed_with.clone_from(&mark.mixed_with);
            }
        }
        self.whole(seq, mark.worktree.as_deref(), &mark.repos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> RepoMark {
        RepoMark {
            repo: "web".into(),
            git_ref: name.into(),
            head: None,
            branch: None,
        }
    }

    fn mark(point: u64, edge: PointEdge, worktree: Option<&str>) -> PointMark {
        PointMark {
            point,
            round: 1,
            edge,
            worktree: worktree.map(str::to_owned),
            repos: vec![repo(&format!("{point}-{edge:?}"))],
            from: Vec::new(),
            mixed_with: Vec::new(),
        }
    }

    #[test]
    fn points_that_advance_together_are_mixed_and_the_others_are_not() {
        use PointEdge::{End, Start};
        let mut marks = PointMarks::default();
        marks.marked(10, &mark(1, Start, None));
        marks.marked(11, &mark(2, Start, None));
        marks.marked(12, &mark(3, Start, Some("tests")));
        assert_eq!(marks.since(1, None, 10), [2]);
        marks.marked(13, &mark(1, End, None));
        // The second one ends after the first one: it saw its end.
        assert_eq!(marks.since(2, None, 11), [1]);
        marks.marked(14, &mark(2, End, None));
        marks.marked(15, &mark(4, Start, None));
        assert!(marks.since(4, None, 15).is_empty());
        // What a worktree brings comes with its points.
        marks.merged(16, "tests");
        assert_eq!(marks.since(4, None, 15), [3]);
        assert!(marks.since(3, Some("tests"), 12).is_empty());
    }

    #[test]
    fn a_point_nobody_said_they_started_starts_at_the_snapshot_before() {
        let mut marks = PointMarks::default();
        marks.snapshot(3, None, &repo("step"));
        let last = marks.last(None).unwrap().clone();
        let done = PointMark {
            from: last.repos,
            ..mark(1, PointEdge::End, None)
        };
        marks.marked(8, &done);
        let span = marks.span(1, 1).unwrap();
        assert_eq!(span.start.as_ref().unwrap().seq, 3);
        assert_eq!(span.start.as_ref().unwrap().repos[0].git_ref, "step");
        assert!(span.holds(5) && !span.holds(3) && !span.holds(9));
        assert_eq!(marks.last(None).unwrap().seq, 8);
    }

    #[test]
    fn a_point_that_goes_on_in_another_folder_is_whole_once_that_one_is_merged() {
        use PointEdge::Start;
        let mut marks = PointMarks::default();
        marks.marked(2, &mark(1, Start, None));
        let whole = |marks: &PointMarks, also| marks.is_whole(marks.span(1, 1).unwrap(), also);
        assert!(whole(&marks, None));
        assert!(!whole(&marks, Some("copy")));
        marks.marked(4, &mark(1, Start, Some("copy")));
        assert!(!whole(&marks, None));
        marks.merged(6, "copy");
        assert!(whole(&marks, None) && whole(&marks, Some("copy")));

        // The other way round, nothing brings the folder of the run into a worktree.
        marks.marked(8, &mark(2, Start, Some("copy")));
        marks.marked(9, &mark(2, Start, None));
        assert!(!marks.is_whole(marks.span(2, 1).unwrap(), None));
    }

    #[test]
    fn a_point_said_started_again_keeps_its_first_start_and_its_last_end() {
        use PointEdge::{End, Start};
        let mut marks = PointMarks::default();
        for (seq, edge) in [(2, Start), (4, End), (6, Start), (8, End)] {
            marks.marked(seq, &mark(1, edge, None));
        }
        let span = marks.span(1, 1).unwrap();
        assert_eq!(span.start.as_ref().unwrap().seq, 2);
        assert_eq!(span.end.as_ref().unwrap().seq, 8);
    }
}
