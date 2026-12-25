//! A second demo of the Board (`--screen board-cases`): one task for each kind of card, so that
//! they are looked at side by side. It keeps some tasks of the first demo and adds its own.

use honeypot_core::ExecutionStatus::Running;

use super::glance::{Facts, action, fact, passed, plan};
use super::points::{PointRow, Points};
use super::*;
use crate::mock::sample::{activity, task};
use honeypot_core::projection::{Activity, FactKind, PlanCount};

const QUOTA: &str = "c-quota";
const MENU: &str = "c-menu";
const FILTERS: &str = "c-filters";
const SLOW: &str = "c-slow";
const RETURNS: &str = "c-returns";
const PACKAGES: &str = "c-packages";

/// `(id, title, minutes since its start)`
const CARDS: [(&str, &str, i64); 6] = [
    (QUOTA, "Quota dans la barre", 35),
    (MENU, "Corriger le menu du téléphone", 18),
    (FILTERS, "Renommer les filtres", 3),
    (SLOW, "Comprendre la lenteur du kanban", 9),
    (RETURNS, "Retours de la démo", 22),
    (PACKAGES, "Mettre à jour les paquets", 6),
];

/// The tasks of the first demo that are here too: a decision, circles, several plans, a wait that
/// ends by itself, and what finished.
const KEPT: [&str; 6] = [
    "t-dates",
    "t-azure",
    BIG_TASK,
    "t-docs",
    "t-journal",
    "t-webhook",
];

const RETURNED: &[PointRow] = &[
    ("Le titre passe sur deux lignes", "done", "dev-1", "Fait."),
    (
        "Agrandir le bouton de fermeture",
        "verified",
        "dev-1",
        "Fait.",
    ),
    ("Le compteur oublie les annulées", "done", "dev-1", "Fait."),
    (
        "Le bouton reste visible sur petit écran",
        "doing",
        "dev-1",
        "",
    ),
    ("Garder le tri après un retour", "todo", "", ""),
    ("Montrer la date en entier au survol", "todo", "", ""),
    ("Renommer « Fini » en « Terminé »", "todo", "", ""),
    ("Le menu passe sous la carte", "todo", "", ""),
];

/// What the cards of this demo say of themselves.
pub(super) fn facts_of(id: &str) -> Facts {
    use Activity::{Checking, Editing, Unknown};
    let does = |tool, what, target, minutes| vec![("dev-1", action(tool, what, target, minutes))];
    match id {
        QUOTA => Facts {
            actions: does("Edit", Editing, "src/quota_bar.rs", 2),
            tests: passed(212, 3, 0),
            plans: vec![PlanCount {
                added: 3,
                ..plan(3, 9, "Barre du bas")
            }],
            facts: vec![
                fact(3, FactKind::TestsPassed { count: Some(212) }),
                fact(9, FactKind::TestsFailed { failed: Some(4) }),
            ],
            ..Facts::default()
        },
        MENU => Facts {
            said: Some((
                "dev-1",
                "Le menu répond au clavier, je vérifie maintenant le lecteur d'écran.",
                1,
            )),
            actions: does("Bash", Checking, "cargo test menu::", 2),
            plans: vec![plan(3, 6, "Lecteur d'écran")],
            files: Some(7),
            ..Facts::default()
        },
        FILTERS => Facts {
            actions: does("Edit", Editing, "src/screens/board.rs", 2),
            files: Some(1),
            ..Facts::default()
        },
        SLOW => Facts {
            said: Some((
                "dev-1",
                "Je mesure le temps de chargement avec 500 cartes.",
                3,
            )),
            files: Some(0),
            ..Facts::default()
        },
        RETURNS => Facts {
            actions: does("Edit", Editing, "src/styles.css", 1),
            files: Some(3),
            facts: vec![fact(
                2,
                FactKind::PointDone {
                    number: 3,
                    text: "Le compteur oublie les annulées".into(),
                },
            )],
            ..Facts::default()
        },
        PACKAGES => {
            let mut actions = does("Bash", Unknown, "", 4);
            actions[0].1.target = None;
            Facts {
                actions,
                plans: vec![plan(0, 3, "Lire les versions")],
                ..Facts::default()
            }
        }
        crate::mock::agent_review::TASK => Facts {
            said: Some((
                "dev-1",
                "La page montre les intervenants. La recherche marche par nom et par société.",
                9,
            )),
            tests: passed(96, 9, 0),
            files: Some(12),
            ..Facts::default()
        },
        _ => Facts::default(),
    }
}

impl MockClient {
    pub fn with_cases(self) -> Self {
        let mut state = self.lock();
        let kept = |id: &TaskId| KEPT.contains(&id.as_str());
        state.tasks.retain(|card| kept(&card.id));
        (state.decisions).retain(|d| kept(&d.task) && d.id.as_str() != "req-dates-format");
        for (id, title, minutes) in CARDS {
            let running = Some(Running);
            let mut card = task(id, "honeypot", title, "bugfix", running, 1, None, vec![]);
            card.activity = activity(2, minutes, 60, minutes);
            card.activity.execution = Some(exec_id(id));
            state.tasks.push(card);
        }
        for decision in &mut state.decisions {
            if let DecisionBody::Permission { command, input, .. } = &mut decision.body {
                *command = "rm src/old_menu.rs src/old_bar.rs tests/old_menu.rs".into();
                input["command"] = command.clone().into();
            }
        }
        state
            .points
            .insert(RETURNS.into(), Points::of(RETURNS, RETURNED));
        drop(state);
        self
    }
}
