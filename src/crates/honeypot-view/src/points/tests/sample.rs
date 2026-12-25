//! A task with a point in each state, at a fixed hour.

use honeypot_client::board::BoardTask;
use honeypot_client::points::{PointsRoute, Recipient, When};
use honeypot_core::projection::{PointAnswer, PointOpinion, PointRound, PointView, TaskPoint};
use honeypot_core::{
    Actor, AgentRef, ItemEntry, ItemStatus, NoteSide, PlaceLines, PointPlace, PointPromise,
};
use jiff::Timestamp;

use crate::board::tests::sample::One;
pub use crate::board::tests::sample::{ago, both, noon};

/// A day before the hour of the tests.
pub const YESTERDAY: i64 = 24 * 60;

pub fn dev() -> AgentRef {
    AgentRef {
        execution: "x-1".into(),
        agent: "dev".to_owned(),
    }
}

/// Its number is its id.
pub fn point(id: u64, text: &str) -> TaskPoint {
    TaskPoint {
        number: u32::try_from(id).unwrap(),
        ..TaskPoint::new(id, ago(YESTERDAY + 60), text, false)
    }
}

/// Sent to Dev and read.
pub fn received(sent: i64) -> PointRound {
    PointRound {
        execution: Some("x-1".into()),
        agent: Some("dev".to_owned()),
        sent_at: Some(ago(sent)),
        received_at: Some(ago(sent)),
        ..PointRound::default()
    }
}

pub fn answered(sent: i64, at: i64, text: Option<&str>) -> PointRound {
    PointRound {
        worker: Some(dev()),
        answer: Some(PointAnswer {
            at: ago(at),
            by: Actor::Agent(dev()),
            status: ItemStatus::Done,
            text: text.map(str::to_owned),
            checked_by: None,
        }),
        ..received(sent)
    }
}

pub fn judged(round: PointRound, at: i64, good: bool, note: Option<&str>) -> PointRound {
    PointRound {
        opinion: Some(PointOpinion {
            at: ago(at),
            good,
            note: note.map(str::to_owned),
            seen: None,
        }),
        ..round
    }
}

pub fn said(at: i64, status: Option<ItemStatus>, text: Option<&str>) -> ItemEntry {
    ItemEntry {
        at: ago(at),
        by: Actor::Agent(dev()),
        status,
        text: text.map(str::to_owned),
    }
}

pub fn code(start: u32, end: u32) -> PointPlace {
    PointPlace::Code {
        repo: None,
        path: "src/menu.tsx".into(),
        revision: Some("abc".into()),
        side: NoteSide::New,
        lines: PlaceLines { start, end },
        excerpt: "<nav class=\"menu\">".into(),
    }
}

/// The runs that still answer: "x-1", not "x-0".
pub fn view(point: &TaskPoint) -> PointView {
    PointView::new(point, |run| run.as_str() == "x-1")
}

pub fn task(points: Vec<TaskPoint>) -> BoardTask {
    let mut task = One::running().task;
    task.title = "Menu sur mobile".into();
    task.points = points.iter().map(view).collect();
    task
}

/// | # | State |
/// |---|-------|
/// | 11 | to review, second round, with a proof |
/// | 12 | to resume, with a remark |
/// | 13 | to resume: the agent stopped, and said why |
/// | 14 | sent, not read |
/// | 15 | in progress for 6 min, on a line of code |
/// | 16 | available, kept for the review |
/// | 17 | available, a picture alone |
/// | 18 | good |
/// | 19 | dropped, with a reason |
pub fn every_state() -> BoardTask {
    let mut to_check = point(11, "Le menu reste ouvert\n\nQuand on appuie sur Échap.");
    to_check.item.status = ItemStatus::Done;
    let first = answered(YESTERDAY, YESTERDAY - 20, Some("Échap ferme le menu."));
    to_check.rounds = vec![
        judged(first, YESTERDAY - 60, false, Some("Pas sur téléphone.")),
        answered(
            90,
            30,
            Some(
                "Échap ferme le menu partout.\n\n`npm test` : 48 tests passent.\n\n![Après](attachments/apres.png)",
            ),
        ),
    ];
    let mut to_resume = point(12, "Les images sont floues");
    to_resume.item.status = ItemStatus::Done;
    let first = answered(120, 100, Some("Images en 2x."));
    to_resume.rounds = vec![judged(
        first,
        60,
        false,
        Some("Encore floues sur la carte."),
    )];
    let mut stopped = point(13, "Réduire le logo");
    stopped.rounds = vec![PointRound {
        execution: Some("x-0".into()),
        ..received(120)
    }];
    stopped.item.log = vec![said(96, None, Some("Il me manque la largeur voulue."))];
    let mut sent = point(14, "Changer la police");
    sent.rounds = vec![PointRound {
        received_at: None,
        ..received(10)
    }];
    let mut doing = point(15, "Aligner le bouton");
    doing.item.status = ItemStatus::Doing;
    doing.place = Some(code(48, 48));
    doing.rounds = vec![PointRound {
        worker: Some(dev()),
        started_at: Some(ago(6)),
        ..received(20)
    }];
    let mut kept = point(16, "Prévenir quand l'adresse est fausse");
    kept.promised = Some(PointPromise::Review);
    let picture = point(17, "![Capture](attachments/capture.png)");
    let mut good = point(18, "Traduire le pied de page");
    good.item.status = ItemStatus::Verified;
    good.rounds = vec![judged(answered(300, 200, None), 180, true, None)];
    let mut dropped = point(19, "Retirer la date");
    dropped.item.status = ItemStatus::Dropped;
    dropped.item.log = vec![ItemEntry {
        by: Actor::Human,
        ..said(50, Some(ItemStatus::Dropped), Some("Le client la garde."))
    }];
    task(vec![
        to_check, to_resume, stopped, sent, doing, kept, picture, good, dropped,
    ])
}

pub fn route(when: When) -> PointsRoute {
    PointsRoute {
        to: Recipient {
            agent: dev(),
            label: "Dev".to_owned(),
        },
        when,
    }
}

/// "12:00" as each language writes it.
pub fn clock(at: Timestamp) -> String {
    crate::viewmodel::local_clock(at)
}
