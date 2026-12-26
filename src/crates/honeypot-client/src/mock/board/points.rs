//! The points the human added to the demo tasks. The one of the mockups has two handled, one in
//! progress, one new; the others are to check, still to do, or forgotten by a stopped task.
//! `t-mails` has one point in each state ([`samples`]).

use std::collections::HashMap;

use honeypot_core::projection::{
    PointView, Projection, TASK_POINTS, TaskPoint, TaskRecord, TaskState,
};
use honeypot_core::{
    AgentRef, EventEnvelope, ItemStatus, PointChange, PointChanged, PointPlace, PointPromise,
    PointsPromised, PointsSending, PointsTo, PrivatePoint, ReviewDraft, TaskEvent,
};
use serde_json::json;

use super::*;
use crate::mock::State;

mod client;
mod guide;
mod samples;

pub use guide::MockGuide;

/// `(text, status, who works on it, last word)`
pub(super) type PointRow = (&'static str, &'static str, &'static str, &'static str);

const POINTS: &[PointRow] = &[
    (
        "Le menu met trop de temps à s'ouvrir sur mobile.\n\nÇa se voit surtout au premier clic.",
        "done",
        LOT_4,
        "Le menu se charge avec la page : 80 ms au lieu de 900.",
    ),
    (
        "Garder l'ancien logo sur la page de connexion.",
        "dropped",
        LOT_4,
        "La page de connexion a déjà l'ancien logo.",
    ),
    (
        "Les images de la page d'accueil sont **trop lourdes**.",
        "doing",
        "lot-5",
        "",
    ),
    (
        "Vérifier aussi la page des tarifs :\n\n- le tableau\n- le bouton d'achat",
        "todo",
        "",
        "",
    ),
];

/// Handled by the agent, not checked yet.
const THEME: &[PointRow] = &[
    (
        "Le texte gris est trop pâle sur fond sombre",
        "done",
        "dev-1",
        "Le contraste passe de 3,1 à 5,2.",
    ),
    (
        "Les cases à cocher disparaissent",
        "done",
        "dev-1",
        "Elles ont un bord clair.",
    ),
    (
        "Le menu garde un fond blanc",
        "done",
        "dev-1",
        "Il suit le thème.",
    ),
    (
        "Les erreurs se lisent mal",
        "done",
        "dev-1",
        "Le rouge est plus clair en thème sombre.",
    ),
    (
        "Le lien actif se voit mal",
        "done",
        "dev-1",
        "Il est souligné et plus clair.",
    ),
];

const MAILS: &[PointRow] = &[
    (
        "Le nom de l'inscrit manque dans l'objet",
        "verified",
        "dev-1",
        "L'objet reprend le prénom et le nom.",
    ),
    ("Traduire aussi le pied de page", "todo", "", ""),
    ("Vérifier les dates en anglais", "todo", "", ""),
];

/// The run stopped before anybody took them.
const SYNC: &[PointRow] = &[
    ("Garder les commentaires des tickets", "todo", "", ""),
    ("Ne pas recréer un ticket déjà fermé", "todo", "", ""),
];

pub(in crate::mock) fn sample_points() -> HashMap<TaskId, Points> {
    let mut all: HashMap<TaskId, Points> = [
        (BIG_TASK, POINTS),
        ("t-theme", THEME),
        ("t-mails", MAILS),
        ("t-sync", SYNC),
    ]
    .into_iter()
    .map(|(task, rows)| (task.into(), Points::of(task, rows)))
    .collect();
    let mut points = |task: &str| all.remove(&TaskId::from(task)).expect("a demo task");
    let samples = [
        (BIG_TASK, samples::kept_private(points(BIG_TASK))),
        ("t-theme", samples::review_being_written(points("t-theme"))),
        ("t-mails", samples::every_state(points("t-mails"))),
    ];
    all.extend(samples.map(|(task, points)| (task.into(), points)));
    all
}

/// Whether an agent of `run` may still answer.
pub(super) fn live(card: &TaskCard, run: &ExecutionId) -> bool {
    use ExecutionStatus as S;
    let works = matches!(
        card.status,
        Some(S::Queued | S::Running | S::WaitingAnswer | S::Paused | S::PausedQuota)
    );
    works && *run == exec_id(card.id.as_str())
}

pub(super) fn views(state: &State, card: &TaskCard) -> Vec<PointView> {
    let points = state.points.get(&card.id).map_or(&[][..], Points::all);
    let view = |point| PointView::new(point, |run| live(card, run));
    points.iter().map(view).collect()
}

/// The points of a demo task, and what the human prepares alone. They follow the same events as
/// those of the service.
#[derive(Clone)]
pub(in crate::mock) struct Points {
    journal: TaskState,
    seq: u64,
    private: Vec<PrivatePoint>,
    draft: ReviewDraft,
}

impl Default for Points {
    fn default() -> Self {
        let mut points = Self {
            journal: TaskState::default(),
            seq: 0,
            private: Vec::new(),
            draft: ReviewDraft::default(),
        };
        // The line 0: the ids of the demo points start at 1.
        let created = json!({
            "type": "task_created", "task": "demo", "title": "", "description": "",
            "projects": [], "success_criteria": [], "ticket_url": null, "external_content": false,
        });
        points.journal.apply(&EventEnvelope {
            v: 1,
            seq: 0,
            ts: mock_ago(5400),
            event: read(created),
        });
        points
    }
}

impl Points {
    /// Those of a demo task: its first run was started with those an agent has.
    pub(super) fn of(task: &str, rows: &[PointRow]) -> Self {
        let mut points = Self::default();
        let run = exec_id(task);
        let at = mock_ago(5400);
        for (text, ..) in rows {
            points.add(at, text, false, None);
        }
        let ids = |of: fn(&PointRow) -> bool| -> Vec<u64> {
            let rows = (1..).zip(rows).filter(|(_, row)| of(row));
            rows.map(|(id, _)| id).collect()
        };
        points.submitted(at, ids(|row| !row.2.is_empty()), &run);
        for (id, &(_, status, doer, note)) in (1..).zip(rows) {
            // "Verified": the human found it good.
            let (status, good) = match status {
                "todo" => continue,
                "doing" => (ItemStatus::Doing, false),
                "dropped" => (ItemStatus::Dropped, false),
                "verified" => (ItemStatus::Done, true),
                _ => (ItemStatus::Done, false),
            };
            points.says(mock_ago(3600), id, (&run, doer), status, note);
            if good {
                points.judged(mock_ago(1800), id, true, None);
            }
        }
        points
    }

    pub(super) fn all(&self) -> &[TaskPoint] {
        &self.record().points
    }

    fn record(&self) -> &TaskRecord {
        self.journal.record.as_ref().expect("created")
    }

    /// Writes an event. Returns its line, the id of a new point.
    fn write(&mut self, ts: Timestamp, event: TaskEvent) -> u64 {
        self.seq += 1;
        self.journal.apply(&EventEnvelope {
            v: 1,
            seq: self.seq,
            ts,
            event,
        });
        self.seq
    }

    fn add(&mut self, at: Timestamp, text: &str, review: bool, place: Option<PointPlace>) -> u64 {
        let added = TaskEvent::PointAdded {
            text: text.into(),
            review,
            replaces: None,
            place: place.map(Box::new),
            came_from: None,
            remark: None,
        };
        self.write(at, added)
    }

    /// What an agent says of a point.
    fn says(
        &mut self,
        at: Timestamp,
        id: u64,
        (run, agent): (&ExecutionId, &str),
        status: ItemStatus,
        note: &str,
    ) {
        let said = TaskEvent::ItemUpdated {
            document: TASK_POINTS.into(),
            item: id.to_string(),
            status,
            by: Actor::Agent(AgentRef {
                execution: run.clone(),
                agent: agent.into(),
            }),
            note: Some(note.to_owned()).filter(|n| !n.is_empty()),
            agent: None,
        };
        self.write(at, said);
    }

    fn change(&mut self, at: Timestamp, id: u64, change: PointChange) {
        self.write(at, TaskEvent::PointChanged(PointChanged { id, change }));
    }

    fn judged(&mut self, at: Timestamp, id: u64, good: bool, note: Option<String>) {
        let seen = None;
        self.change(at, id, PointChange::Judged { good, note, seen });
    }

    fn promise(&mut self, at: Timestamp, ids: Vec<u64>, to: Option<PointPromise>) {
        self.write(at, TaskEvent::PointsPromised(PointsPromised { ids, to }));
    }

    /// In the first words of a run, or in the answer to a review: read as soon as sent.
    fn submitted(&mut self, at: Timestamp, ids: Vec<u64>, run: &ExecutionId) {
        if ids.is_empty() {
            return;
        }
        let sent = TaskEvent::PointsSubmitted {
            ids,
            execution: run.clone(),
            sending: None,
            settles: None,
        };
        self.write(at, sent);
    }

    /// In a message to an agent, that nothing read yet.
    fn message(&mut self, at: Timestamp, ids: Vec<u64>, to: &AgentRef) {
        let key = format!("sending-{}", self.seq);
        let announced = TaskEvent::PointsSubmitted {
            ids: Vec::new(),
            execution: to.execution.clone(),
            sending: Some(PointsSending {
                key: key.clone(),
                ids: ids.clone(),
                to: PointsTo::Agent {
                    execution: to.execution.clone(),
                    agent: to.agent.clone(),
                    message: format!("message-{}", self.seq),
                },
            }),
            settles: None,
        };
        self.write(at, announced);
        let sent = TaskEvent::PointsSubmitted {
            ids,
            execution: to.execution.clone(),
            sending: None,
            settles: Some(key),
        };
        self.write(at, sent);
    }

    /// `ids` and those promised for that moment.
    fn with_promised(&self, ids: &[u64], moment: PointPromise) -> Vec<u64> {
        let promised = self.all().iter().filter(|p| p.promised == Some(moment));
        let promised = promised.map(|p| p.id);
        let ids: Vec<u64> = ids.iter().copied().chain(promised).collect();
        self.record().point_ids(&ids)
    }

    /// A run starts with these points.
    pub(in crate::mock) fn launch(&mut self, ids: &[u64], run: &ExecutionId) {
        let ids = self.with_promised(ids, PointPromise::NextBatch);
        self.submitted(Timestamp::now(), ids, run);
    }

    /// A run took these points and answered them all.
    pub(in crate::mock) fn answered(&mut self, ids: &[u64], run: &ExecutionId) {
        let now = Timestamp::now();
        self.submitted(now, ids.to_vec(), run);
        for id in ids {
            self.says(
                now,
                *id,
                (run, "dev-1"),
                ItemStatus::Done,
                "Corrigé, avec un test.",
            );
        }
    }

    /// The human asks for corrections with these points.
    pub(super) fn corrections(&mut self, ids: &[u64], run: &ExecutionId) {
        let ids = self.with_promised(ids, PointPromise::Review);
        self.submitted(Timestamp::now(), ids, run);
    }
}
