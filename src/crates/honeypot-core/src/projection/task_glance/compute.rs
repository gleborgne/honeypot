//! The glance of a task, put together from its journal and from its runs.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use jiff::Timestamp;

use super::run::{RunGlance, SeenAgent};
use super::*;
use crate::projection::{PointState, TaskPoint, TaskRecord, point_state};
use crate::{
    Actor, DocumentKind, DocumentRecord, ItemRecord, ItemStatus, QuestionRecord, same_question,
};

impl TaskGlance {
    /// `runs`: those of the task in any order; `leading`: the one that says where the task stands
    /// ([`TaskRecord::leading_execution`]). `files`: the count of Git, when there is one.
    pub fn of(
        record: &TaskRecord,
        documents: &BTreeMap<String, DocumentRecord>,
        mut runs: Vec<RunGlance>,
        leading: Option<&ExecutionId>,
        files: Option<FileCount>,
    ) -> Self {
        let place = |id: &ExecutionId| record.executions.iter().position(|e| e.execution == *id);
        runs.sort_by_key(|run| {
            let below = record
                .execution(&run.execution)
                .is_some_and(|e| e.origin.is_some());
            let leads = Some(&run.execution) == leading;
            (!leads, below, Reverse(place(&run.execution)))
        });
        let plans = plans(documents, &mut runs);
        let (agents, more_agents) = agents(&mut runs);
        let lead = agents.first().map(|a| LeadAgent {
            execution: a.execution.clone(),
            id: a.id.clone(),
            label: a.label.clone(),
        });
        let action = agents.first().and_then(|a| a.action.clone());
        Self {
            lead,
            said: runs
                .iter()
                .filter_map(|r| r.said.as_ref())
                .max_by_key(|said| said.at)
                .cloned(),
            action,
            tests: newest_tests(runs.iter()),
            facts: facts(&record.points, documents, &runs),
            questions: open_questions(documents, &runs),
            plans,
            points: count_points(&record.points, |id| live_in(runs.iter(), id)),
            files: files.or_else(|| written(runs.iter())),
            agents,
            more_agents,
            // Only the service knows who could do the parts.
            team_offered: None,
            landed: None,
            resumed_at: (runs.iter())
                .find(|run| Some(&run.execution) == leading)
                .and_then(|run| run.resumed_at),
            last_agent_end: runs.iter().filter_map(|run| run.last_agent_end).max(),
        }
    }
}

fn open_questions(
    documents: &BTreeMap<String, DocumentRecord>,
    runs: &[RunGlance],
) -> OpenQuestions {
    let mut asked: Vec<&String> = runs.iter().flat_map(|run| &run.asked).collect();
    let mut open: Vec<&QuestionRecord> = documents
        .values()
        .flat_map(|document| &document.questions)
        .filter(|record| record.needs_answer())
        .filter(|record| {
            // One request answers one question of a document.
            let twin = asked
                .iter()
                .position(|text| same_question(text, &record.question.text));
            twin.map(|at| asked.remove(at)).is_none()
        })
        .collect();
    open.sort_by_key(|record| record.asked_at);
    OpenQuestions {
        count: open.len() as u32,
        first: open.first().map(|r| r.question.text.trim().to_owned()),
    }
}

/// The one that stands for the task first, then those that work, then those that wait.
fn agents(runs: &mut [RunGlance]) -> (Vec<GlanceAgent>, usize) {
    let mut all: Vec<SeenAgent> = runs
        .iter_mut()
        .flat_map(|run| std::mem::take(&mut run.agents))
        .collect();
    // The runs come in order: the first match is the one of the run that leads.
    let lead = (all.iter().position(|a| a.chief && a.works()))
        .or_else(|| all.iter().position(SeenAgent::works))
        .or_else(|| all.iter().position(|a| a.chief));
    if let Some(at) = lead {
        let lead = all.remove(at);
        all.insert(0, lead);
        all[1..].sort_by_key(|a| (!a.works(), !a.chief));
    }
    let more = all.len().saturating_sub(MAX_GLANCE_AGENTS);
    let listed = all.into_iter().take(MAX_GLANCE_AGENTS);
    (listed.map(|a| a.agent).collect(), more)
}

/// The last tests of `runs`, and how many files were written after them.
pub(in crate::projection) fn newest_tests<'a>(
    runs: impl Iterator<Item = &'a RunGlance> + Clone,
) -> Option<TestResult> {
    let last = runs.clone().flat_map(|r| &r.tests).max_by_key(|t| t.at)?;
    let mut since: Vec<u64> = runs
        .flat_map(|r| &r.written)
        .filter(|(_, at)| *at > last.at)
        .map(|(mark, _)| *mark)
        .collect();
    since.sort_unstable();
    since.dedup();
    Some(TestResult {
        changes_since: since.len() as u32,
        ..last.clone()
    })
}

/// What the agents said they wrote, each file once.
pub(in crate::projection) fn written<'a>(
    runs: impl Iterator<Item = &'a RunGlance> + Clone,
) -> Option<FileCount> {
    let all = || runs.clone().flat_map(|r| &r.written);
    let at = all().map(|(_, at)| *at).max()?;
    let mut files: Vec<u64> = all().map(|(mark, _)| *mark).collect();
    files.sort_unstable();
    files.dedup();
    Some(FileCount {
        count: files.len() as u32,
        exact: false,
        at,
    })
}

/// The plans of the task, then the steps of its recipe, then the lists of its agents, then the
/// audits and the reports. The first one is the measure of the task.
fn plans(documents: &BTreeMap<String, DocumentRecord>, runs: &mut [RunGlance]) -> Vec<PlanCount> {
    let of_kind = |kind: DocumentKind, shown: PlanKind| {
        let mut found: Vec<(&String, &DocumentRecord)> = documents
            .iter()
            .filter(|(_, d)| d.kind == kind && !d.items.is_empty())
            .collect();
        found.sort_by_key(|(_, d)| d.created_at);
        let counts: Vec<PlanCount> = found
            .into_iter()
            .map(|(name, document)| tracked(name, document, shown))
            .collect();
        counts
    };
    let mut plans = of_kind(DocumentKind::Plan, PlanKind::Plan);
    // Only the run that leads: the recipes of the others are parts of the same work.
    plans.extend(runs.first_mut().and_then(|run| run.recipe.take()));
    // Keep an active task plan or recipe ahead of individual work. Otherwise follow
    // the agent doing the work, even when its parent is still waiting on a step.
    let mut primary = plans.iter().position(|p| p.doing > 0);
    // Once nobody works, only the run that leads tells how far the work went.
    let all_over = runs.iter().all(|run| run.over);
    for (n, run) in runs.iter_mut().enumerate() {
        if !run.over || (all_over && n == 0) {
            if primary.is_none() && !run.over {
                primary = run
                    .lists
                    .iter()
                    .position(|plan| {
                        plan.doing > 0
                            && run.agents.iter().any(|a| {
                                a.works() && plan.owner.as_deref() == Some(a.agent.id.as_str())
                            })
                    })
                    .map(|i| plans.len() + i);
            }
            plans.append(&mut run.lists);
        }
    }
    plans.extend(of_kind(DocumentKind::Audit, PlanKind::Audit));
    plans.extend(of_kind(DocumentKind::Report, PlanKind::Report));
    if let Some(i) = primary.or_else(|| plans.iter().position(|p| p.doing > 0)) {
        plans[..=i].rotate_right(1);
    }
    plans
}

fn tracked(name: &str, document: &DocumentRecord, kind: PlanKind) -> PlanCount {
    let counts = document.counts();
    let current = document
        .items
        .iter()
        .find(|i| i.status == ItemStatus::Doing)
        .map(|i| i.title.clone());
    PlanCount {
        kind,
        owner: Some(name.to_owned()),
        owner_label: None,
        done: counts.handled() as u32,
        doing: counts.doing as u32,
        total: counts.total as u32,
        added: document.added,
        current,
    }
}

/// Whether an agent of `execution` may still answer.
pub(in crate::projection) fn live_in<'a>(
    mut runs: impl Iterator<Item = &'a RunGlance>,
    execution: &ExecutionId,
) -> bool {
    runs.any(|run| run.live && run.execution == *execution)
}

/// How many points are where, and the first ones an agent may take.
pub fn count_points(all: &[TaskPoint], run_is_live: impl Fn(&ExecutionId) -> bool) -> PointCount {
    let mut count = PointCount::default();
    for point in all {
        match point_state(point, &run_is_live) {
            PointState::Available | PointState::ToResume | PointState::Sent => {
                count.todo += 1;
                if count.next.len() < MAX_NEXT_POINTS {
                    count.next.push(NextPoint {
                        id: point.id,
                        number: point.number,
                        text: point.item.title.clone(),
                    });
                }
            }
            PointState::Doing => count.doing += 1,
            PointState::ToCheck => count.to_check += 1,
            PointState::Good | PointState::Dropped => count.closed += 1,
        }
    }
    count
}

fn facts(
    points: &[TaskPoint],
    documents: &BTreeMap<String, DocumentRecord>,
    runs: &[RunGlance],
) -> Vec<GlanceFact> {
    let mut facts = tests_seen(runs);
    facts.extend(runs.iter().flat_map(|r| r.steps_done.iter().cloned()));
    for point in points {
        if let Some(at) = done_at(&point.item) {
            facts.push(GlanceFact {
                at,
                kind: FactKind::PointDone {
                    number: point.number,
                    text: point.item.title.clone(),
                },
            });
        }
    }
    for (name, document) in documents {
        facts.push(GlanceFact {
            at: document.updated_at,
            kind: FactKind::DocumentPublished {
                name: name.clone(),
                title: document.title.clone(),
            },
        });
        let steps = document.items.iter().filter_map(|item| {
            Some(GlanceFact {
                at: done_at(item)?,
                kind: FactKind::StepDone {
                    text: item.title.clone(),
                },
            })
        });
        facts.extend(steps.filter(|_| document.kind == DocumentKind::Plan));
    }
    facts.sort_by_key(|fact| Reverse(fact.at));
    facts.truncate(MAX_FACTS);
    facts
}

/// The tests of the task, latest first. Several runs with the same result are one fact: the last
/// of them.
fn tests_seen(runs: &[RunGlance]) -> Vec<GlanceFact> {
    let mut tests: Vec<&TestResult> = runs.iter().flat_map(|r| &r.tests).collect();
    tests.sort_by_key(|t| Reverse(t.at));
    tests.dedup_by_key(|t| t.passed);
    let fact = |test: &TestResult| GlanceFact {
        at: test.at,
        kind: match test.passed {
            true => FactKind::TestsPassed { count: test.count },
            false => FactKind::TestsFailed {
                failed: test.failed,
            },
        },
    };
    tests.into_iter().map(fact).collect()
}

/// When an agent last said it was done, if it still is.
fn done_at(item: &ItemRecord) -> Option<Timestamp> {
    if !matches!(item.status, ItemStatus::Done | ItemStatus::Verified) {
        return None;
    }
    let entries = item.log.iter().rev();
    let mut done = entries.filter(|e| e.status == Some(ItemStatus::Done));
    done.find(|e| !matches!(e.by, Actor::Human)).map(|e| e.at)
}
