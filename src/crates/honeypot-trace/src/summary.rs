//! What the lines say together: where the time and the tokens go.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::{HarnessKind, TokenUsage};

use crate::line::{Cause, Family, Line, NoteEnd, ToolUse, What};

/// Most lines of [`Summary::slowest`].
const SLOWEST: usize = 15;

#[derive(Debug, Default)]
pub struct Summary {
    /// In the order they first appear.
    pub agents: Vec<AgentSum>,
    /// The turns by what started them.
    pub causes: BTreeMap<Vec<Cause>, TurnSum>,
    /// The turns by the harness and the model that played them.
    pub models: BTreeMap<String, TurnSum>,
    pub tools: Vec<(String, ToolUse)>,
    /// By the name of its work.
    pub concierge: BTreeMap<String, ConciergeSum>,
    pub upkeep: Upkeep,
    /// The most expensive first.
    pub calls: Vec<CallSum>,
    /// The long calls, the longest first.
    pub slowest: Vec<Line>,
    /// How many times somebody waited for the human, and how long in all.
    pub asked: u32,
    pub asked_ms: u64,
    pub lost: u64,
}

/// Turns added up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TurnSum {
    pub turns: u32,
    pub ms: u64,
    pub tools_ms: u64,
    pub tokens: TokenUsage,
    /// Turns whose harness gave no count, or that were cut.
    pub uncounted: u32,
    /// Turns counted without the part read from a cache.
    pub cache_unknown: u32,
    /// What HoneyPot wrote in their messages.
    pub own_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSum {
    pub run: String,
    pub agent: String,
    pub profile: Option<String>,
    pub harness: Option<HarnessKind>,
    /// Those it worked with.
    pub models: BTreeSet<String>,
    pub turns: TurnSum,
    pub sessions: u32,
    /// Sessions that could not start.
    pub not_started: u32,
    pub start_ms: u64,
    pub queued_ms: u64,
    /// Half of its turns said or did something within this time.
    pub first_ms: Option<u64>,
    /// The tools of HoneyPot and the instructions, given at each new conversation.
    pub given_bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConciergeSum {
    pub sessions: u32,
    /// Those that did not finish.
    pub failed: u32,
    pub ms: u64,
    pub queued_ms: u64,
    pub tokens: TokenUsage,
    pub uncounted: u32,
    pub cache_unknown: u32,
    pub given_bytes: u64,
}

/// How the summary of the tasks is kept up to date.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Upkeep {
    pub batches: u32,
    /// From the end of the work to the logbook.
    pub batch_late: Spread,
    pub notes: u32,
    /// From the end of the work to the note. Those the human asked for again are left out.
    pub note_late: Spread,
    /// Why there was none.
    pub no_note: BTreeMap<String, u32>,
    pub refused_lines: u32,
    /// Notes the human rewrote.
    pub corrected: u32,
    pub documents: u32,
    /// Documents published more than once.
    pub new_versions: u32,
    pub editions: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Spread {
    pub half: Option<u64>,
    pub most: Option<u64>,
}

impl Spread {
    fn of(mut all: Vec<u64>) -> Self {
        all.sort_unstable();
        Self {
            half: all.get(all.len() / 2).copied(),
            most: all.last().copied(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallSum {
    pub family: Family,
    pub name: String,
    pub count: u64,
    pub total_ms: u64,
    pub max_ms: u64,
    pub bytes: u64,
}

impl Summary {
    /// `lines`: in the order of time, as [`read`](crate::read) gives them.
    pub fn of(lines: &[Line]) -> Self {
        let mut out = Self::default();
        let mut agents: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut first: Vec<Vec<u64>> = Vec::new();
        let mut tools: BTreeMap<String, ToolUse> = BTreeMap::new();
        let mut calls: BTreeMap<(Family, String), CallSum> = BTreeMap::new();
        let mut waiting: BTreeMap<String, &Line> = BTreeMap::new();
        let (mut batch_late, mut note_late) = (Vec::new(), Vec::new());

        for line in lines {
            if let (Some(run), Some(agent)) = (&line.run, &line.agent) {
                agents
                    .entry((run.clone(), agent.clone()))
                    .or_insert_with(|| {
                        out.agents.push(AgentSum::new(run, agent));
                        first.push(Vec::new());
                        out.agents.len() - 1
                    });
            }
            let at = line.run.clone().zip(line.agent.clone());
            let at = at.and_then(|key| agents.get(&key).copied());
            let ms = line.ms.unwrap_or(0);
            match &line.what {
                What::Created { profile, .. } => {
                    if let Some(at) = at {
                        out.agents[at].profile = Some(profile.clone());
                    }
                }
                What::Session(start) => {
                    let Some(at) = at else { continue };
                    let agent = &mut out.agents[at];
                    agent.profile = Some(start.profile.clone());
                    agent.harness = Some(start.harness);
                    agent.models.extend(start.model.clone());
                    agent.sessions += 1;
                    agent.start_ms += ms;
                    agent.queued_ms += start.queued_ms;
                    agent.not_started += u32::from(start.failed);
                    if !start.resumed && !start.failed {
                        agent.given_bytes += start.instructions_bytes + start.tools_bytes;
                    }
                }
                What::Turn(work) => {
                    let mut turn = TurnSum {
                        turns: 1,
                        ms,
                        tools_ms: work.tools_ms,
                        own_bytes: work.own_bytes + work.added_bytes,
                        ..TurnSum::default()
                    };
                    match work.tokens {
                        Some(tokens) => {
                            turn.tokens = tokens;
                            turn.cache_unknown = u32::from(tokens.cached_input_tokens.is_none());
                        }
                        None => turn.uncounted = 1,
                    }
                    let causes = work.causes.iter().copied().collect();
                    out.causes.entry(causes).or_default().add(turn);
                    if let Some(harness) = work.harness {
                        let model = work.model.as_deref().unwrap_or("-");
                        let name = format!("{harness} {model}");
                        out.models.entry(name).or_default().add(turn);
                    }
                    for (name, used) in &work.tools {
                        tools.entry(name.clone()).or_default().add(*used);
                    }
                    if let Some(at) = at {
                        out.agents[at].turns.add(turn);
                        out.agents[at].models.extend(work.model.clone());
                        first[at].extend(work.first_ms);
                    }
                }
                What::Concierge {
                    work,
                    queued_ms,
                    rules_bytes,
                    prompt_bytes,
                    tokens,
                    outcome,
                    ..
                } => {
                    let sum = out.concierge.entry(work.clone()).or_default();
                    sum.sessions += 1;
                    sum.failed += u32::from(outcome != "finished");
                    sum.ms += ms;
                    sum.queued_ms += queued_ms;
                    sum.given_bytes += rules_bytes + prompt_bytes;
                    match tokens {
                        Some(tokens) => {
                            sum.tokens = sum.tokens.plus(*tokens);
                            sum.cache_unknown += u32::from(tokens.cached_input_tokens.is_none());
                        }
                        None => sum.uncounted += 1,
                    }
                }
                What::Batch { late_ms, .. } => {
                    out.upkeep.batches += 1;
                    batch_late.push(*late_ms);
                }
                What::Note {
                    asked,
                    late_ms,
                    refused_lines,
                    end,
                    ..
                } => {
                    out.upkeep.refused_lines += refused_lines;
                    match end {
                        NoteEnd::Saved => {
                            out.upkeep.notes += 1;
                            note_late.extend(late_ms.filter(|_| !asked));
                        }
                        NoteEnd::None(why) => {
                            *out.upkeep.no_note.entry(why.clone()).or_default() += 1;
                        }
                    }
                }
                What::Document { version, .. } => {
                    out.upkeep.documents += 1;
                    out.upkeep.new_versions += u32::from(*version > 1);
                }
                What::Edition { .. } => out.upkeep.editions += 1,
                What::Corrected { .. } => out.upkeep.corrected += 1,
                What::Calls {
                    family,
                    name,
                    count,
                    total_ms,
                    max_ms,
                    bytes,
                } => {
                    let sum = calls
                        .entry((*family, name.clone()))
                        .or_insert_with(|| CallSum {
                            family: *family,
                            name: name.clone(),
                            count: 0,
                            total_ms: 0,
                            max_ms: 0,
                            bytes: 0,
                        });
                    sum.count += count;
                    sum.total_ms += total_ms;
                    sum.max_ms = sum.max_ms.max(*max_ms);
                    sum.bytes += bytes;
                }
                What::Tool { .. } | What::Slow { .. } => out.slowest.push(line.clone()),
                What::Asked { request, .. } => {
                    out.asked += 1;
                    waiting.insert(request.clone(), line);
                }
                What::Answered {
                    request,
                    withdrawn,
                    concierge,
                } => {
                    if let Some(asked) = waiting.remove(request) {
                        if *withdrawn || *concierge {
                            out.asked -= 1;
                            continue;
                        }
                        let waited = line.at.duration_since(asked.at).as_millis();
                        out.asked_ms += u64::try_from(waited).unwrap_or(0);
                    }
                }
                What::Lost { count } => out.lost += count,
                What::Service { .. }
                | What::Run { .. }
                | What::Prepared { .. }
                | What::Step { .. }
                | What::Status { .. }
                | What::Unknown => {}
            }
        }

        for (agent, first) in out.agents.iter_mut().zip(first) {
            agent.first_ms = Spread::of(first).half;
        }
        out.upkeep.batch_late = Spread::of(batch_late);
        out.upkeep.note_late = Spread::of(note_late);
        out.tools = tools.into_iter().collect();
        out.tools.sort_by_key(|(_, t)| std::cmp::Reverse(t.ms));
        out.calls = calls.into_values().collect();
        out.calls.sort_by_key(|c| std::cmp::Reverse(c.total_ms));
        out.slowest.sort_by_key(|l| std::cmp::Reverse(l.ms));
        out.slowest.truncate(SLOWEST);
        out
    }

    pub fn turns(&self) -> TurnSum {
        let mut all = TurnSum::default();
        for sum in self.causes.values() {
            all.add(*sum);
        }
        all
    }
}

impl TurnSum {
    fn add(&mut self, other: Self) {
        self.turns += other.turns;
        self.ms += other.ms;
        self.tools_ms += other.tools_ms;
        self.tokens = self.tokens.plus(other.tokens);
        self.uncounted += other.uncounted;
        self.cache_unknown += other.cache_unknown;
        self.own_bytes += other.own_bytes;
    }
}

impl AgentSum {
    fn new(run: &str, agent: &str) -> Self {
        Self {
            run: run.to_owned(),
            agent: agent.to_owned(),
            profile: None,
            harness: None,
            models: BTreeSet::new(),
            turns: TurnSum::default(),
            sessions: 0,
            not_started: 0,
            start_ms: 0,
            queued_ms: 0,
            first_ms: None,
            given_bytes: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::line::{AgentWork, SessionStart, TurnEnd};

    fn turn(cause: Cause, tokens: Option<u64>) -> Line {
        let work = AgentWork {
            harness: Some(HarnessKind::Claude),
            model: Some(if tokens.is_some() { "opus" } else { "haiku" }.to_owned()),
            causes: [cause].into(),
            own_bytes: 100,
            first_ms: Some(40),
            tools_ms: 300,
            tools: [(
                "Bash".to_owned(),
                ToolUse {
                    n: 2,
                    ms: 300,
                    ..ToolUse::default()
                },
            )]
            .into(),
            tokens: tokens.map(|input_tokens| TokenUsage {
                input_tokens,
                output_tokens: 1,
                cached_input_tokens: None,
            }),
            end: Some(TurnEnd::Completed),
            ..AgentWork::default()
        };
        Line::now(What::Turn(Box::new(work)))
            .took(Duration::from_secs(1))
            .run("r1")
            .agent("dev-1")
    }

    fn note(asked: bool, late_ms: u64, end: NoteEnd) -> Line {
        Line::now(What::Note {
            batch: "r1-1".to_owned(),
            asked,
            late_ms: Some(late_ms),
            source_bytes: None,
            refused_lines: 1,
            end,
        })
    }

    #[test]
    fn turns_are_added_up_by_agent_and_by_cause() {
        let start = Line::now(What::Session(SessionStart {
            profile: "dev".to_owned(),
            harness: HarnessKind::Claude,
            model: None,
            effort: None,
            resumed: false,
            failed: false,
            handover: false,
            queued_ms: 7,
            instructions_bytes: 10,
            tools_bytes: 20,
            skills: 0,
            mcp_servers: 0,
        }));
        let summary = Summary::of(&[
            start.run("r1").agent("dev-1"),
            turn(Cause::Start, Some(50)),
            turn(Cause::Agents, Some(20)),
            turn(Cause::Agents, None),
        ]);
        let [agent] = summary.agents.as_slice() else {
            panic!("{summary:?}");
        };
        assert_eq!((agent.turns.turns, agent.turns.ms), (3, 3000));
        assert_eq!((agent.queued_ms, agent.given_bytes), (7, 30));
        assert_eq!(agent.first_ms, Some(40));
        let woken = summary.causes[&vec![Cause::Agents]];
        assert_eq!((woken.turns, woken.tokens.input_tokens), (2, 20));
        assert_eq!(woken.uncounted, 1);
        assert_eq!(summary.turns().tokens.input_tokens, 70);
        assert_eq!(summary.tools[0].1.n, 6);
        // The cache was told by none of the two counted ones.
        assert_eq!(summary.turns().cache_unknown, 2);
        let models: Vec<_> = summary
            .models
            .iter()
            .map(|(m, t)| (m.as_str(), t.turns))
            .collect();
        assert_eq!(models, [("claude haiku", 1), ("claude opus", 2)]);
        assert_eq!(agent.models.len(), 2);
    }

    #[test]
    fn a_note_asked_for_again_says_nothing_of_the_delay() {
        let summary = Summary::of(&[
            note(false, 40_000, NoteEnd::Saved),
            note(true, 9_000_000, NoteEnd::Saved),
            note(false, 1, NoteEnd::None("budget".to_owned())),
        ]);
        let upkeep = summary.upkeep;
        assert_eq!((upkeep.notes, upkeep.refused_lines), (2, 3));
        assert_eq!(upkeep.note_late.most, Some(40_000));
        assert_eq!(upkeep.no_note["budget"], 1);
    }

    #[test]
    fn only_what_the_human_answered_counts_as_their_wait() {
        let at = |ms: i64, what| Line {
            at: jiff::Timestamp::from_millisecond(ms).unwrap(),
            ..Line::now(what)
        };
        let asked = |ms, request: &str| {
            let (request, kind) = (request.to_owned(), "question".to_owned());
            at(ms, What::Asked { request, kind })
        };
        let over = |ms, request: &str, withdrawn, concierge| {
            let request = request.to_owned();
            at(
                ms,
                What::Answered {
                    request,
                    withdrawn,
                    concierge,
                },
            )
        };
        let summary = Summary::of(&[
            asked(0, "a"),
            asked(0, "b"),
            asked(0, "c"),
            over(10, "a", false, false),
            over(500, "b", true, false),
            over(900, "c", false, true),
        ]);
        assert_eq!((summary.asked, summary.asked_ms), (1, 10));
    }

    #[test]
    fn every_line_is_read_back_and_one_of_a_later_version_is_kept() {
        let lines = [
            turn(Cause::Start, Some(5)),
            note(false, 3, NoteEnd::None("quota".to_owned())),
            note(true, 3, NoteEnd::Saved),
        ];
        for line in lines {
            let text = serde_json::to_string(&line).unwrap();
            assert_eq!(serde_json::from_str::<Line>(&text).unwrap(), line, "{text}");
        }
        let later = r#"{"at":"2027-01-02T00:00:00Z","type":"from_later","x":1}"#;
        let read: Line = serde_json::from_str(later).unwrap();
        assert_eq!(read.what, What::Unknown);
    }
}
