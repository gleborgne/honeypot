//! The decisions that wait in the demo, and the verdict's criteria.

use super::*;
use crate::mock::board;
use honeypot_core::{ProjectId, RequestId, StepId, TaskId};

/// A long line, as agents write them: many reads around the one command that acts.
const MIGRATE: &str = "cd /c/projets/api-events; ls migrations | tail -5; \
cat migrations/0041_index_events.sql | head -40; \
sed -n 1,60p migrations/0042_dates_utc.sql; grep -rn \"timestamp\" src/models | head -30; \
psql $DATABASE_URL -v ON_ERROR_STOP=1 -f migrations/0042_dates_utc.sql 2>&1 | tail -20; \
npm run test:dates; git status --short";

pub(in crate::mock) fn sample_decisions() -> Vec<Decision> {
    let d = |id: &str,
             task: &str,
             title: &str,
             project: &str,
             step: &str,
             minutes_ago: u32,
             body: DecisionBody| Decision {
        id: RequestId::from(id),
        execution: exec_id(task),
        task: TaskId::from(task),
        task_title: title.into(),
        project: ProjectId::from(project),
        project_name: match project {
            "api-events" => "API Événements".into(),
            "inwink-front" => "Inwink Front".into(),
            "honeypot" => "HoneyPot".into(),
            other => other.into(),
        },
        step: StepId::from(step),
        minutes_ago,
        asked_at: None,
        body,
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    };
    let mut decisions = vec![
        d(
            "req-perm",
            "t-dates",
            "Migrer l'API dates",
            "api-events",
            "implementation",
            2,
            DecisionBody::Permission {
                agent: "dev-2".into(),
                command: MIGRATE.into(),
                reason: "La migration change le type de 3 colonnes de dates. Je dois l'appliquer à la base de test pour lancer les tests.".into(),
                tool: "Bash".into(),
                input: serde_json::json!({
                    "command": MIGRATE,
                    "description": "La migration change le type de 3 colonnes de dates. Je dois l'appliquer à la base de test pour lancer les tests.",
                }),
            },
        ),
        // The same task asks twice: another of its agents, at the same time.
        d(
            "req-dates-format",
            "t-dates",
            "Migrer l'API dates",
            "api-events",
            "implementation",
            1,
            DecisionBody::Question {
                text: "Les anciens clients de l'API envoient des dates sans fuseau horaire. Faut-il les refuser, ou les lire comme des heures de Paris ?".into(),
                options: vec!["Les refuser".into(), "Heures de Paris".into()],
            },
        ),
        d(
            "req-question",
            "t-csv",
            "Export CSV des inscrits",
            "inwink-front",
            "corriger",
            6,
            DecisionBody::Question {
                text: "L'export CSV doit-il garder les dates en heure de Paris, ou passer en UTC (l'heure universelle, sans décalage) ? Les deux formats existent déjà dans le code.".into(),
                options: vec!["Heure de Paris".into(), "UTC".into()],
            },
        ),
        d(
            "req-lot6",
            board::BIG_TASK,
            "Refacto perf, vague 2",
            "inwink-front",
            "chantier",
            6,
            DecisionBody::Question {
                text: "Lot 6 : le cache des sessions peut-il garder les données 5 minutes ?".into(),
                options: vec!["Oui, 5 minutes".into(), "Non, 1 minute".into()],
            },
        ),
        d(
            "prop-search",
            board::BIG_TASK,
            "Refacto perf, vague 2",
            "inwink-front",
            "chantier",
            70,
            DecisionBody::TaskProposal {
                title: "La recherche recharge toute la page".into(),
                description: "Je l'ai vu en travaillant sur le lot 4. Ce n'est pas dans l'audit : je n'y touche pas.".into(),
                criteria: vec![],
                proposed_by: "lot-4".into(),
            },
        ),
        d(
            "req-failure",
            "t-cache",
            "Vider le cache des projections",
            "honeypot",
            "tests",
            11,
            DecisionBody::StepFailure {
                agent: None,
                error: "cargo test projection:: → 2 échecs\n  projection::rebuild_after_clear ... FAILED\n  projection::keeps_order ... FAILED".into(),
            },
        ),
        d(
            "req-plan",
            "t-schema",
            "Schéma JSON des orchestrations",
            "honeypot",
            "validation-plan",
            8,
            DecisionBody::PlanReview {
                plan_file: "plan.md".into(),
                author: "analyste".into(),
                title: "Plan en 4 étapes".into(),
                steps: vec![
                    "Lire un lien Azure DevOps et en extraire l'organisation, le projet et l'identifiant.".into(),
                    "Appeler l'API pour lire le titre, la description et les critères du ticket.".into(),
                    "Créer la tâche avec ces champs, et garder le lien dans task.md.".into(),
                    "Ajouter un test avec un faux serveur Azure DevOps.".into(),
                ],
                criteria: vec![
                    "Coller un lien de ticket crée une tâche avec ce lien.".into(),
                    "Le lien est visible sur la carte et dans task.md.".into(),
                    "Les anciens journaux se relisent sans erreur.".into(),
                ],
            },
        ),
        d(
            "req-diff",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "relecture-humaine",
            25,
            DecisionBody::DiffReview {
                summary: "Le thème sombre couvre les 14 écrans du back-office. Les contrastes passent le seuil d'accessibilité. Un point reste ouvert : les graphiques gardent un fond blanc.".into(),
                files: 14,
                last_step: true,
                unchanged: false,
                verdict: Some(sample_verdict()),
            },
        ),
        d(
            "prop-charts",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "implementation",
            40,
            DecisionBody::TaskProposal {
                title: "Adapter les graphiques au thème sombre".into(),
                description: "Les graphiques gardent un fond blanc en thème sombre. Ils sont dessinés par une bibliothèque à part : il faut lui passer les couleurs du thème.".into(),
                criteria: vec![
                    "Les graphiques suivent le thème choisi.".into(),
                    "Aucun fond blanc ne reste en thème sombre.".into(),
                ],
                proposed_by: "dev-1".into(),
            },
        ),
        d(
            "prop-dead-code",
            "t-dates",
            "Migrer l'API dates",
            "api-events",
            "implementation",
            95,
            DecisionBody::TaskProposal {
                title: "Supprimer l'ancien format de date".into(),
                description: String::new(),
                criteria: vec![],
                proposed_by: "reviewer".into(),
            },
        ),
    ];
    // A diff review left waiting for hours: the card says "overdue".
    if let Some(late) = decisions.iter_mut().find(|d| d.id.as_str() == "req-diff") {
        late.minutes_ago = 5 * 60 + 10;
        late.overdue = true;
    }
    // Stuck tasks (one per stall rule) come first.
    let stuck = |id: &str,
                 task: &str,
                 title: &str,
                 project: &str,
                 step: &str,
                 agent: Option<&str>,
                 minutes_ago: u32,
                 rule: StallRule,
                 details: StallDetails| Decision {
        id: RequestId::from(id),
        execution: exec_id(task),
        task: TaskId::from(task),
        task_title: title.into(),
        project: ProjectId::from(project),
        project_name: match project {
            "inwink-front" => "Inwink Front".into(),
            "honeypot" => "HoneyPot".into(),
            other => other.into(),
        },
        step: StepId::from(step),
        minutes_ago,
        asked_at: None,
        body: DecisionBody::StuckAlert {
            rule,
            agent: agent.map(str::to_owned),
            details,
        },
        overdue: false,
        concierge_until: None,
        agent_at_work: false,
    };
    let mut alerts = vec![
        stuck(
            "alert-quota",
            "t-quota",
            "Quota Claude dans la barre",
            "honeypot",
            "review",
            Some("reviewer"),
            25,
            StallRule::NoProgress,
            StallDetails {
                minutes: Some(25),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-azure",
            "t-azure",
            "Import des tickets Azure DevOps",
            "honeypot",
            "implementation",
            Some("dev-2"),
            14,
            StallRule::RepeatedError,
            StallDetails {
                count: Some(4),
                error: Some(
                    "cargo test azure::parses_work_item ... FAILED: expected field `fields.System.Title`"
                        .into(),
                ),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-azure-tests",
            "t-azure",
            "Import des tickets Azure DevOps",
            "honeypot",
            "implementation",
            Some("dev-2"),
            22,
            StallRule::LongAction,
            StallDetails {
                minutes: Some(22),
                action: Some("cargo test --workspace".into()),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-theme",
            "t-theme",
            "Thème sombre du back-office",
            "inwink-front",
            "relecture-auto",
            None,
            3,
            StallRule::LoopNearMax,
            StallDetails {
                iteration: Some(3),
                max_iterations: Some(3),
                ..StallDetails::default()
            },
        ),
        stuck(
            "alert-azure-circles",
            "t-azure",
            "Import des tickets Azure DevOps",
            "honeypot",
            "implementation",
            Some("dev-1"),
            3,
            StallRule::GoesInCircles,
            StallDetails {
                count: Some(4),
                cause: Some(CirclesCause::SameCheck),
                subject: Some("lit un ticket sans titre".into()),
                attempts: azure_attempts(),
                ..StallDetails::default()
            },
        ),
    ];
    alerts.append(&mut decisions);
    alerts
}

/// The four tries of the agent that goes in circles, oldest first: the first one changed nothing.
fn azure_attempts() -> Vec<StallAttempt> {
    [
        (29, &[][..]),
        (20, &["src/ticket.rs", "tests/ticket.rs"]),
        (11, &["src/ticket.rs"]),
        (3, &["src/ticket.rs"]),
    ]
    .into_iter()
    .map(|(minutes, files)| StallAttempt {
        at: mock_ago(minutes * 60),
        text: "expected field `fields.System.Title`".into(),
        files: files.iter().map(|f| (*f).to_owned()).collect(),
    })
    .collect()
}

/// The reviewer agent of the demo found a blocker in the dark theme.
pub(in crate::mock) fn sample_verdict() -> VerdictView {
    VerdictView {
        kind: VerdictKind::ChangesRequested,
        agent: "review-adverse".into(),
        points: vec!["Le choix du thème n'est pas gardé après rechargement de la page.".into()],
        criteria: sample_verdict_criteria(),
    }
}

pub(in crate::mock) fn sample_verdict_criteria() -> Vec<CriterionView> {
    let who = || "review-adverse".to_owned();
    vec![
        CriterionView {
            text: "Tous les écrans du back-office suivent le thème.".into(),
            proof: Proof::VerifiedBy(who()),
            checked: true,
            comment: Some("Les 14 écrans ont été parcourus.".into()),
        },
        CriterionView {
            text: "Les contrastes passent 4,5 pour 1.".into(),
            proof: Proof::AutoTest("theme.spec.ts".into()),
            checked: true,
            comment: None,
        },
        CriterionView {
            text: "Le choix du thème est gardé après rechargement.".into(),
            proof: Proof::NotMet(who()),
            checked: false,
            comment: Some("Le thème revient au clair après F5.".into()),
        },
    ]
}
