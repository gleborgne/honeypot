//! The update of HoneyPot in words: the chip of the header, the band of the Board while the agents
//! end their action, the question before cutting them, and how it went.

use honeypot_client::app_update::{HeldAgent, HeldAgentState, HeldRun, HoldState, LastUpdate};
use honeypot_core::TaskId;
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;

use crate::viewmodel::{format_age, format_duration, seconds_since};

/// How this copy of the app gets a new version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// The app installs it.
    ByItself,
    /// Linux: the person runs a command.
    ByCommand,
    /// Built from the sources, or unpacked by hand.
    Never,
}

/// A version newer than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub news: Vec<String>,
    pub page: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Stage {
    /// Nothing newer is known.
    #[default]
    Nothing,
    /// Known, not downloaded.
    Found,
    Downloading {
        done: u64,
        total: u64,
    },
    /// Downloaded. Linux: with the command that installs it.
    Ready {
        command: Option<String>,
    },
    /// The agents end their action.
    Waiting,
    /// The service stops, then the app.
    Installing,
    /// Linux: installed; HoneyPot must start again.
    Installed,
}

/// How the last update ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    Updated,
    Failed { detail: String },
}

/// All the app knows of its update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppUpdate {
    /// The version of the app.
    pub current: String,
    pub way: Way,
    pub offer: Option<Offer>,
    pub stage: Stage,
    pub checking: bool,
    pub checked_at: Option<Timestamp>,
    /// Why the last check, or the download, did not work.
    pub problem: Option<String>,
    /// What the service said last.
    pub hold: Option<HoldState>,
    /// Everything is ready, but the person is writing.
    pub writing: bool,
    /// The runs go on by themselves afterwards.
    pub resume: bool,
    /// Told until it is dismissed, with what became of the runs.
    pub ending: Option<(Ending, LastUpdate)>,
}

impl AppUpdate {
    pub fn new(current: &str, way: Way) -> Self {
        Self {
            current: current.to_owned(),
            way,
            offer: None,
            stage: Stage::Nothing,
            checking: false,
            checked_at: None,
            problem: None,
            hold: None,
            writing: false,
            resume: true,
            ending: None,
        }
    }

    /// The chip of the header. `on_board`: the band says it already.
    pub fn chip(&self, on_board: bool) -> Option<String> {
        self.offer.as_ref()?;
        Some(tr(match self.stage {
            Stage::Nothing | Stage::Downloading { .. } => return None,
            Stage::Waiting | Stage::Installing if on_board => return None,
            Stage::Found => "ui.update.chip.found",
            Stage::Ready { .. } => "ui.update.chip.ready",
            Stage::Waiting => "ui.update.chip.waiting",
            Stage::Installing => "ui.update.chip.installing",
            Stage::Installed => "ui.update.chip.installed",
        }))
    }

    /// The first line of the settings card.
    pub fn status(&self) -> String {
        let version = self.offer.as_ref().map(|o| o.version.clone());
        let version = [("version", version.unwrap_or_default())];
        if self.way == Way::Never {
            return tr("ui.update.status.never");
        }
        if self.checking {
            return tr("ui.update.status.checking");
        }
        match &self.stage {
            Stage::Nothing if self.problem.is_some() => tr("ui.update.status.failed"),
            Stage::Nothing if self.checked_at.is_none() => tr("ui.update.status.unknown"),
            Stage::Nothing => tr("ui.update.status.latest"),
            Stage::Found => trf("ui.update.status.found", &version),
            Stage::Downloading { done, total } => {
                let percent = (done * 100).checked_div(*total).unwrap_or(0);
                let [version] = version;
                let args = [version, ("percent", percent.to_string())];
                trf("ui.update.status.downloading", &args)
            }
            Stage::Ready { .. } => trf("ui.update.status.ready", &version),
            Stage::Waiting => trf("ui.update.status.waiting", &version),
            Stage::Installing => trf("ui.update.status.installing", &version),
            Stage::Installed => trf("ui.update.status.installed", &version),
        }
    }

    /// The line under it.
    pub fn status_help(&self, now: Timestamp) -> String {
        if self.way == Way::Never {
            return self.have(tr("ui.update.status.never_help"));
        }
        if let Some(problem) = &self.problem {
            return problem.clone();
        }
        match self.checked_at {
            Some(at) => {
                let minutes = (seconds_since(at, now) / 60) as u32;
                let age = [("age", format_age(minutes))];
                self.have(trf("ui.update.status.checked", &age))
            }
            None => self.have(String::new()),
        }
    }

    fn have(&self, more: String) -> String {
        let have = trf("ui.update.have", &[("version", self.current.clone())]);
        format!("{have} {more}").trim().to_owned()
    }

    /// What a click on "Update" does, before the buttons: "2 agents work.", then the rest.
    pub fn what_happens(&self) -> (Option<String>, String) {
        let working = self.hold.as_ref().map_or(0, working_agents);
        if working == 0 {
            return (None, tr("ui.update.pop.alone"));
        }
        let rest = if self.resume {
            "ui.update.pop.resumes"
        } else {
            "ui.update.pop.stops"
        };
        (
            Some(trn("ui.update.pop.working", working)),
            trn(rest, working),
        )
    }

    pub fn waiting_title(&self) -> String {
        if self.stage == Stage::Installing {
            return tr("ui.update.band.installing");
        }
        let hold = self.hold.as_ref();
        let left = hold.map_or(0, |h| {
            lines(h, self.resume).iter().filter(|l| l.works()).count()
        });
        if left > 0 {
            trn("ui.update.band.title", left)
        } else if self.writing {
            tr("ui.update.band.writing")
        } else {
            tr("ui.update.band.soon")
        }
    }

    /// The question before cutting the agents.
    pub fn cut_question(&self, now: Timestamp) -> (String, String) {
        let empty = HoldState::default();
        cut_question(self.hold.as_ref().unwrap_or(&empty), self.resume, now)
    }

    /// What the card of a task says of the update: a word beside its title, and a sentence in
    /// place of its own.
    pub fn on_card(&self, task: &TaskId) -> Option<(String, Option<String>)> {
        if let Stage::Waiting | Stage::Installing = self.stage {
            let mut runs = self.hold.iter().flat_map(|h| &h.runs);
            let run = runs.find(|run| run.task.as_ref() == Some(task))?;
            if run.waits_for_human {
                return None;
            }
            if !run.at_rest {
                return Some((tr("ui.update.card.ending"), None));
            }
            let after = if self.resume {
                "ui.update.card.goes_on"
            } else {
                "ui.update.card.stays"
            };
            return Some((tr("ui.update.card.paused"), Some(tr(after))));
        }
        None
    }

    /// The title and the text of the band after the restart.
    pub fn ending_words(&self) -> Option<(String, String)> {
        let (ending, last) = self.ending.as_ref()?;
        let version = [("version", self.current.clone())];
        Some(match ending {
            Ending::Updated => (
                trf("ui.update.done.title", &version),
                after_words(last).join(" "),
            ),
            Ending::Failed { .. } => {
                let mut words = vec![trf("ui.update.failed.text", &version)];
                words.extend(after_words(last));
                (tr("ui.update.failed.title"), words.join(" "))
            }
        })
    }
}

fn after_words(last: &LastUpdate) -> Vec<String> {
    let named = |key: &str, tasks: &[honeypot_client::app_update::StoppedTask]| {
        let names: Vec<String> = (tasks.iter())
            .map(|t| trf("ui.update.quoted", &[("task", t.title.clone())]))
            .collect();
        let count = tasks.len().to_string();
        (count != "0").then(|| trf(key, &[("n", count), ("names", names.join(", "))]))
    };
    let resumed = (last.resumed > 0).then(|| trn("ui.update.done.resumed", last.resumed));
    (resumed.into_iter())
        .chain(named("ui.update.done.waiting", &last.waiting))
        .chain(named("ui.update.done.stopped", &last.stopped))
        .collect()
}

/// The agents a click would let end their action.
pub fn working_agents(hold: &HoldState) -> usize {
    (hold.runs.iter().flat_map(|run| &run.agents))
        .filter(|agent| agent.state == HeldAgentState::Working)
        .count()
}

/// One line of the band.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The name of the agent; empty when the line is not about one.
    pub agent: String,
    /// Its task, or what works.
    pub what: String,
    pub state: LineState,
    /// Cut now, its step starts again from the beginning.
    again: bool,
    resume: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineState {
    Works { since: Option<Timestamp> },
    Ready,
    WaitsForHuman,
}

impl Line {
    pub fn works(&self) -> bool {
        matches!(self.state, LineState::Works { .. })
    }

    /// "Ends its action, for 4 min".
    pub fn words(&self, now: Timestamp) -> String {
        match self.state {
            LineState::Works { since } => {
                let words = tr(if self.again {
                    "ui.update.line.step"
                } else {
                    "ui.update.line.works"
                });
                match since.map(|at| (seconds_since(at, now) / 60) as u32) {
                    Some(minutes) if minutes > 0 => {
                        let age = format_duration(minutes);
                        trf("ui.update.line.for", &[("what", words), ("age", age)])
                    }
                    _ => words,
                }
            }
            LineState::Ready if self.resume => tr("ui.update.line.ready"),
            LineState::Ready => tr("ui.update.line.stays"),
            LineState::WaitsForHuman => tr("ui.update.line.waits"),
        }
    }
}

/// Who works, who is ready, who waits: one line for each agent, those at work first.
pub fn lines(hold: &HoldState, resume: bool) -> Vec<Line> {
    let mut lines: Vec<Line> = (hold.runs.iter())
        .flat_map(|run| run_lines(run, resume))
        .collect();
    let mut works = |what: String| {
        lines.push(Line {
            agent: String::new(),
            what,
            state: LineState::Works { since: None },
            again: false,
            resume,
        });
    };
    if hold.chats > 0 {
        works(trn("ui.update.line.chats", hold.chats));
    }
    if hold.concierge {
        works(tr("ui.update.line.concierge"));
    }
    lines.sort_by_key(|line| match line.state {
        LineState::Works { .. } => 0,
        LineState::Ready => 1,
        LineState::WaitsForHuman => 2,
    });
    lines
}

fn run_lines(run: &HeldRun, resume: bool) -> Vec<Line> {
    let line = |agent: &str, state| Line {
        agent: agent.to_owned(),
        what: run.title.clone(),
        state,
        again: run.starts_step_again,
        resume,
    };
    let of = |agent: &HeldAgent| {
        let state = match agent.state {
            HeldAgentState::Working => LineState::Works { since: agent.since },
            HeldAgentState::WaitsForHuman => LineState::WaitsForHuman,
            HeldAgentState::AtRest => LineState::Ready,
        };
        line(&agent.name, state)
    };
    let mut lines: Vec<Line> = run.agents.iter().map(of).collect();
    if !run.at_rest && !lines.iter().any(Line::works) {
        // A check, a commit, the next turn of a loop: no agent works at this moment.
        let state = LineState::Works { since: None };
        match lines.iter_mut().find(|l| l.state == LineState::Ready) {
            Some(first) => first.state = state,
            None => lines.push(line("", state)),
        }
    } else if lines.is_empty() {
        let state = if run.waits_for_human {
            LineState::WaitsForHuman
        } else {
            LineState::Ready
        };
        lines.push(line("", state));
    }
    lines
}

fn cut_question(hold: &HoldState, resume: bool, now: Timestamp) -> (String, String) {
    let lines = lines(hold, resume);
    let cut: Vec<&Line> = lines.iter().filter(|l| l.works()).collect();
    let agents: Vec<&&Line> = cut.iter().filter(|l| !l.agent.is_empty()).collect();
    let mut text = Vec::new();
    let title = match agents.as_slice() {
        [] => tr("ui.update.cut.title"),
        [one] => {
            let since = match one.state {
                LineState::Works { since } => since,
                _ => None,
            };
            text.push(match since {
                Some(at) => {
                    let age = format_age((seconds_since(at, now) / 60) as u32);
                    trf("ui.update.cut.loses_since", &[("age", age)])
                }
                None => trn("ui.update.cut.loses", 1),
            });
            trf("ui.update.cut.title_one", &[("name", one.agent.clone())])
        }
        many => {
            text.push(trn("ui.update.cut.loses", many.len()));
            trn("ui.update.cut.title_many", many.len())
        }
    };
    let loops: Vec<String> = (cut.iter().filter(|l| l.again))
        .map(|l| trf("ui.update.quoted", &[("task", l.what.clone())]))
        .collect();
    if !agents.is_empty() {
        let after = if resume {
            "ui.update.cut.resumes"
        } else {
            "ui.update.cut.stays"
        };
        text.push(trn(after, agents.len()));
    }
    if !loops.is_empty() {
        let mut loops = loops;
        loops.dedup();
        text.push(trf("ui.update.cut.again", &[("tasks", loops.join(", "))]));
    }
    if hold.chats > 0 {
        text.push(trn("ui.update.cut.chats", hold.chats));
    }
    if text.is_empty() {
        text.push(tr("ui.update.cut.little"));
    }
    (title, text.join(" "))
}

#[cfg(test)]
mod tests;
