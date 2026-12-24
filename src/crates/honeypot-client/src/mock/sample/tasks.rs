//! The demo tasks of the Board.

use super::*;
use crate::mock::board;
use honeypot_core::{ExecutionStatus, ProjectId, TaskId};
use jiff::Timestamp;

#[allow(clippy::too_many_arguments)]
pub(in crate::mock) fn task(
    id: &str,
    project: &str,
    title: &str,
    orch: &str,
    status: Option<ExecutionStatus>,
    done: usize,
    human: Option<usize>,
    badges: Vec<Badge>,
) -> TaskCard {
    TaskCard {
        id: TaskId::from(id),
        project: ProjectId::from(project),
        project_name: mock_project_name(project),
        title: title.into(),
        orchestration: orch.into(),
        status,
        steps_total: if orch == "bugfix" { 5 } else { 7 },
        steps_done: done,
        human_step: human,
        current_step: None,
        minutes: None,
        badges,
        ticket: None,
        depends_on: Vec::new(),
        depends_on_title: None,
        activity: TaskActivity::default(),
    }
}

/// Demo times of a task: its current step (1-based) started `step_min` minutes ago, its last
/// journal event `quiet_s` seconds ago, its execution `total_min` minutes ago.
pub(in crate::mock) fn activity(
    step: usize,
    step_min: i64,
    quiet_s: i64,
    total_min: i64,
) -> TaskActivity {
    TaskActivity {
        step_number: Some(step),
        step_started_at: Some(mock_ago(step_min * 60)),
        last_event_at: Some(mock_ago(quiet_s)),
        started_at: Some(mock_ago(total_min * 60)),
        ..Default::default()
    }
}

pub(in crate::mock) fn sample_tasks() -> Vec<TaskCard> {
    use ExecutionStatus::*;
    let mut codex = task(
        "t-codex",
        "honeypot",
        "Connecteur Codex en ACP",
        "feature-standard",
        None,
        0,
        None,
        vec![Badge::BlockedBy(1)],
    );
    codex.depends_on = vec![TaskId::from("t-quota")];
    codex.depends_on_title = Some("Quota Claude dans la barre".into());
    let mut azure = task(
        "t-azure",
        "honeypot",
        "Import des tickets Azure DevOps",
        "feature-standard",
        Some(Running),
        2,
        Some(4),
        vec![Badge::Agents(4), Badge::Minutes(18)],
    );
    azure.ticket = Some("AB#4812".into());
    azure.current_step = Some("implementation".into());
    azure.minutes = Some(18);
    let mut quota = task(
        "t-quota",
        "honeypot",
        "Quota Claude dans la barre",
        "feature-standard",
        Some(Running),
        3,
        Some(4),
        vec![Badge::InReviewStep],
    );
    quota.current_step = Some("review".into());
    quota.minutes = Some(4);
    let mut dates = task(
        "t-dates",
        "api-events",
        "Migrer l'API dates",
        "feature-standard",
        Some(WaitingAnswer),
        2,
        Some(4),
        vec![Badge::PermissionAsked],
    );
    dates.current_step = Some("implementation".into());
    let mut schema = task(
        "t-schema",
        "honeypot",
        "Schéma JSON des orchestrations",
        "feature-standard",
        Some(WaitingAnswer),
        1,
        Some(1),
        vec![Badge::PlanToValidate],
    );
    schema.current_step = Some("validation-plan".into());
    let mut csv = task(
        "t-csv",
        "inwink-front",
        "Export CSV des inscrits",
        "bugfix",
        Some(WaitingAnswer),
        1,
        Some(3),
        vec![Badge::Question],
    );
    csv.current_step = Some("corriger".into());
    let mut cache = task(
        "t-cache",
        "honeypot",
        "Vider le cache des projections",
        "bugfix",
        Some(WaitingAnswer),
        2,
        Some(3),
        vec![Badge::StepFailed],
    );
    cache.current_step = Some("tests".into());
    let mut perf = task(
        "t-perf",
        "honeypot",
        "Accélérer le chargement du kanban",
        "feature-standard",
        Some(Failed),
        3,
        None,
        vec![Badge::StepFailed],
    );
    perf.minutes = Some(26);
    let mut sync = task(
        "t-sync",
        "api-events",
        "Synchroniser les tickets Jira",
        "bugfix",
        Some(Interrupted),
        2,
        None,
        vec![],
    );
    sync.minutes = Some(14);
    let mut docs = task(
        "t-docs",
        "honeypot",
        "Documenter l'API v1",
        "feature-standard",
        Some(PausedQuota),
        2,
        None,
        vec![],
    );
    docs.minutes = Some(9);
    let theme = task(
        "t-theme",
        "inwink-front",
        "Thème sombre du back-office",
        "feature-standard",
        Some(WaitingReview),
        4,
        Some(4),
        vec![Badge::Files(14)],
    );
    // Waits for a free Claude slot: the harness runs its 4 agents already.
    let mut lint = task(
        "t-lint",
        "honeypot",
        "Règles clippy du workspace",
        "feature-standard",
        Some(Queued),
        0,
        None,
        vec![],
    );
    lint.activity.waiting_slot = Some("claude".into());
    // Started, but its next agents wait for a Codex slot.
    let mut i18n = task(
        "t-mails",
        "inwink-front",
        "Traduire les e-mails d'inscription",
        "bugfix",
        Some(Running),
        1,
        None,
        vec![],
    );
    i18n.current_step = Some("corriger".into());
    i18n.activity.waiting_slot = Some("codex".into());
    let mut wave = task(
        board::BIG_TASK,
        "inwink-front",
        "Refacto perf, vague 2",
        "feature-standard",
        Some(WaitingAnswer),
        3,
        None,
        vec![Badge::Question, Badge::Agents(4)],
    );
    wave.current_step = Some("implementation".into());
    // Tasks not started that wait for one task only.
    let after = |id: &str, title: &str, first: &str, first_title: &str| {
        let badges = vec![Badge::BlockedBy(1)];
        let mut card = task(id, "inwink-front", title, "bugfix", None, 0, None, badges);
        card.depends_on = vec![TaskId::from(first)];
        card.depends_on_title = Some(first_title.into());
        card
    };
    let csv_title = "Export CSV des inscrits";
    let mut tasks = vec![
        wave,
        codex,
        after(
            "t-rapports",
            "Ranger les anciens rapports",
            "t-csv",
            csv_title,
        ),
        after(
            "t-stats",
            "Statistiques des inscriptions par jour",
            "t-csv",
            csv_title,
        ),
        after(
            "t-logo",
            "Logo pour le thème sombre",
            "t-theme",
            "Thème sombre du back-office",
        ),
        task(
            board::GROUP_TASK,
            "api-events",
            "Renouveler les certificats partout",
            "bugfix",
            None,
            0,
            None,
            vec![],
        ),
        task(
            "t-idee",
            api::NO_PROJECT,
            "Comparer deux outils de suivi des erreurs",
            "feature-standard",
            None,
            0,
            None,
            vec![],
        ),
        task(
            "t-trans",
            "honeypot",
            "Bouton Transformer en test",
            "feature-standard",
            None,
            0,
            None,
            vec![Badge::Scheduled(
                api::parse_local_time("2026-12-02 09:00", Timestamp::now())
                    .unwrap_or(Timestamp::UNIX_EPOCH),
            )],
        ),
        task(
            "t-sort",
            "inwink-front",
            "Corriger le tri des sessions",
            "bugfix",
            None,
            0,
            None,
            vec![],
        ),
        azure,
        quota,
        lint,
        i18n,
        dates,
        schema,
        csv,
        cache,
        theme,
        perf,
        sync,
        docs,
        task(
            "t-journal",
            "honeypot",
            "Journal JSONL versionné",
            "feature-standard",
            Some(Succeeded),
            7,
            None,
            vec![Badge::PullRequest {
                number: 41,
                merged: true,
            }],
        ),
        task(
            "t-webhook",
            "api-events",
            "Webhook d'inscription",
            "bugfix",
            Some(Succeeded),
            5,
            None,
            vec![Badge::PullRequest {
                number: 208,
                merged: false,
            }],
        ),
    ];
    // Demo times: (current step, its start in min, last sign of life in s, start in min).
    for card in &mut tasks {
        let slot = card.activity.waiting_slot.take();
        card.activity = match card.id.as_str() {
            board::BIG_TASK => activity(5, 126, 6 * 60, 23 * 60),
            "t-azure" => activity(3, 18, 20, 41),
            // Quiet for 9 minutes: the Board says so.
            "t-quota" => activity(4, 12, 9 * 60, 35),
            "t-lint" => activity(1, 3, 3 * 60, 3),
            "t-mails" => activity(2, 6, 6 * 60, 15),
            "t-dates" => activity(3, 9, 2 * 60, 30),
            "t-schema" => activity(2, 8, 8 * 60, 14),
            "t-csv" => activity(2, 12, 6 * 60, 20),
            "t-cache" => activity(3, 15, 11 * 60, 33),
            "t-theme" => activity(5, 25, 25 * 60, 70),
            "t-perf" => activity(4, 30, 52 * 60, 64),
            "t-sync" => activity(3, 20, 95 * 60, 110),
            "t-docs" => activity(3, 9, 16 * 60, 40),
            "t-journal" => activity(7, 50, 48 * 60, 120),
            "t-webhook" => activity(5, 30, 25 * 60, 75),
            _ => TaskActivity::default(),
        };
        card.activity.waiting_slot = slot;
        if card.status.is_some() {
            card.activity.execution = Some(exec_id(card.id.as_str()));
        }
        if let Some(status) = card.status {
            card.activity.reason = demo_reason(&exec_id(card.id.as_str()), status);
        }
    }
    tasks
}
