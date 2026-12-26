//! Tasks made by hand, at a fixed hour, for the tests of the words.

use honeypot_client::board::BoardTask;
use honeypot_client::{CirclesCause, Decision, DecisionBody, StallDetails, StallRule};
use honeypot_core::projection::{
    Activity, FactKind, FileCount, GlanceAction, GlanceAgent, GlanceFact, PlanCount, PlanKind,
    Said, TaskGlance, TestResult, TestSource, WaitReason,
};
use honeypot_core::{AgentRunStatus, ExecutionStatus, KanbanColumn, Visit};
use jiff::{SignedDuration, Timestamp};

use super::super::*;
use super::{Data, data};

/// One task, what is asked about it, and the hour.
pub struct One {
    pub task: BoardTask,
    pub inbox: Vec<Decision>,
    pub now: Timestamp,
}

/// Noon on the clock of this PC, a day when no clock changes: "2 hours ago" is the same day, and
/// a day ago is noon too.
pub fn noon() -> Timestamp {
    let noon = jiff::civil::date(2026, 2, 11).at(12, 0, 0, 0);
    let zoned = noon.to_zoned_datetime(jiff::tz::TimeZone::system());
    zoned.expect("an hour that exists").timestamp()
}

pub fn ago(minutes: i64) -> Timestamp {
    noon() - SignedDuration::from_mins(minutes)
}

impl One {
    /// A running task: one agent at work, nothing else known.
    pub fn running() -> Self {
        let Data { tasks, .. } = data();
        let mut task = tasks
            .into_iter()
            .find(|t| t.id.as_str() == "t-azure")
            .unwrap();
        task.status = Some(ExecutionStatus::Running);
        task.column = KanbanColumn::InProgress;
        task.progress = None;
        task.doing = None;
        task.closed_at = None;
        task.document_names.clear();
        task.created_at = ago(60);
        task.updated_at = ago(1);
        task.agents = 1;
        task.glance = TaskGlance {
            agents: vec![agent("dev", "Dev")],
            ..TaskGlance::default()
        };
        Self {
            task,
            inbox: Vec::new(),
            now: noon(),
        }
    }

    pub fn glance(&mut self) -> &mut TaskGlance {
        &mut self.task.glance
    }

    /// Nobody works any more.
    pub fn idle(mut self, status: ExecutionStatus) -> Self {
        self.task.status = Some(status);
        self.task.column = KanbanColumn::of_task(Some(status), false);
        self.task.agents = 0;
        self.task.glance.agents.clear();
        self
    }

    pub fn asks(mut self, body: DecisionBody) -> Self {
        let Data { inbox, .. } = data();
        let mut decision = inbox.into_iter().next().unwrap();
        decision.id = format!("ask-{}", self.inbox.len()).into();
        decision.task = self.task.id.clone();
        decision.body = body;
        decision.minutes_ago = 3;
        decision.concierge_until = None;
        decision.agent_at_work = false;
        self.inbox.push(decision);
        self
    }

    pub fn on<T>(&self, tell: impl FnOnce(&Row, &Scene<'_>) -> T) -> T {
        let scene = Scene {
            tasks: std::slice::from_ref(&self.task),
            cards: &[],
            inbox: &self.inbox,
            now: self.now,
        };
        let board = scene.board(None);
        tell(board.find(&self.task.id).expect("the task"), &scene)
    }

    pub fn say(&self) -> Say {
        self.on(sentence)
    }

    /// In French, then in English.
    pub fn both<T>(&self, tell: impl Fn(&Row, &Scene<'_>) -> T) -> [T; 2] {
        both(|| self.on(&tell))
    }

    /// The whole sentence, in French then in English.
    pub fn says(&self) -> [String; 2] {
        self.both(|row, scene| sentence(row, scene).whole())
    }
}

/// The same thing in French, then in English.
pub fn both<T>(tell: impl Fn() -> T) -> [T; 2] {
    ["fr", "en"].map(|tag| {
        let _here = honeypot_i18n::use_locale_here(tag);
        tell()
    })
}

pub fn agent(id: &str, label: &str) -> GlanceAgent {
    GlanceAgent {
        execution: "x-1".into(),
        id: id.to_owned(),
        label: Some(label.to_owned()),
        status: AgentRunStatus::Running,
        wait: None,
        wait_for: Vec::new(),
        action: None,
        since: Some(ago(5)),
    }
}

pub fn waits(id: &str, label: &str, wait: WaitReason) -> GlanceAgent {
    GlanceAgent {
        wait: Some(wait),
        ..agent(id, label)
    }
}

pub fn said(text: &str, minutes: i64) -> Said {
    Said {
        text: text.to_owned(),
        execution: "x-1".into(),
        agent: "dev".to_owned(),
        label: Some("Dev".to_owned()),
        at: ago(minutes),
    }
}

pub fn action(tool: &str, activity: Activity, target: &str, minutes: i64) -> GlanceAction {
    GlanceAction {
        tool: tool.to_owned(),
        activity,
        target: (!target.is_empty()).then(|| target.to_owned()),
        purpose: None,
        started_at: ago(minutes),
    }
}

pub fn passed(count: u32, minutes: i64) -> TestResult {
    TestResult {
        passed: true,
        count: Some(count),
        failed: None,
        name: None,
        at: ago(minutes),
        source: TestSource::Recognised,
        changes_since: 0,
    }
}

pub fn failed(failed: u32, count: u32, minutes: i64) -> TestResult {
    TestResult {
        passed: false,
        failed: Some(failed),
        ..passed(count, minutes)
    }
}

pub fn fact(kind: FactKind, minutes: i64) -> GlanceFact {
    GlanceFact {
        at: ago(minutes),
        kind,
    }
}

pub fn files(count: u32, exact: bool) -> FileCount {
    FileCount {
        count,
        exact,
        at: ago(1),
    }
}

pub fn plan(kind: PlanKind, done: u32, total: u32) -> PlanCount {
    PlanCount {
        kind,
        owner: None,
        owner_label: None,
        done,
        doing: u32::from(done < total),
        total,
        added: 0,
        current: None,
    }
}

pub fn question(text: &str) -> DecisionBody {
    DecisionBody::Question {
        text: text.to_owned(),
        options: Vec::new(),
    }
}

pub fn permission(command: &str, reason: &str) -> DecisionBody {
    DecisionBody::Permission {
        command: command.to_owned(),
        reason: reason.to_owned(),
        agent: "dev".to_owned(),
        tool: "Bash".to_owned(),
        input: serde_json::json!({ "command": command }),
    }
}

pub fn stuck(rule: StallRule, details: StallDetails) -> DecisionBody {
    DecisionBody::StuckAlert {
        rule,
        agent: None,
        details,
    }
}

pub fn circles(cause: CirclesCause, count: u32, subject: &str) -> DecisionBody {
    let details = StallDetails {
        cause: Some(cause),
        count: Some(count),
        subject: (!subject.is_empty()).then(|| subject.to_owned()),
        ..StallDetails::default()
    };
    stuck(StallRule::GoesInCircles, details)
}

pub fn visit(minutes: i64) -> Visit {
    Visit::starting(ago(minutes))
}
