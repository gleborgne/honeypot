//! What the demo tasks show from outside: the facts of each card ([`TaskGlance`]). One task per
//! situation the screens must tell apart; the texts are user content, like the rest of the demo.
//!
//! The agents, their waits and the points follow the state of the demo: an answer given in the
//! demo changes them.

use honeypot_core::projection::{
    Activity, FactKind, FileCount, GlanceAction, GlanceAgent, GlanceFact, LeadAgent, OpenQuestions,
    PlanCount, PlanKind, Said, TaskGlance, TestResult, TestSource, WaitReason, count_points,
};
use honeypot_core::{AgentRunStatus, ExecutionStatus, ItemCounts, ItemStatus, same_question};
use jiff::Timestamp;

use super::*;
use crate::mock::State;
use crate::results::AnswerState;

/// The facts of one demo task that its card does not hold. Times in minutes ago.
#[derive(Default)]
pub(in crate::mock) struct Facts {
    /// `(agent, text, minutes)`
    pub said: Option<(&'static str, &'static str, i64)>,
    /// `(agent, action)`: what each agent does.
    pub actions: Vec<(&'static str, GlanceAction)>,
    pub tests: Option<TestResult>,
    pub plans: Vec<PlanCount>,
    pub files: Option<u32>,
    pub facts: Vec<GlanceFact>,
}

fn ago(minutes: i64) -> Timestamp {
    mock_ago(minutes * 60)
}

pub(in crate::mock) fn action(
    tool: &str,
    activity: Activity,
    target: &str,
    minutes: i64,
) -> GlanceAction {
    GlanceAction {
        tool: tool.into(),
        activity,
        target: Some(target.into()),
        purpose: None,
        started_at: ago(minutes),
    }
}

/// `changes`: files written since.
pub(super) fn passed(count: u32, minutes: i64, changes: u32) -> Option<TestResult> {
    Some(TestResult {
        passed: true,
        count: Some(count),
        failed: Some(0),
        name: Some("cargo test".into()),
        at: ago(minutes),
        source: TestSource::Declared,
        changes_since: changes,
    })
}

fn failed(failed: u32, count: u32, minutes: i64) -> Option<TestResult> {
    Some(TestResult {
        passed: false,
        failed: Some(failed),
        ..passed(count, minutes, 0)?
    })
}

/// The to-do list of the only agent, or of the chief.
pub(in crate::mock) fn plan(done: u32, total: u32, current: &str) -> PlanCount {
    PlanCount {
        kind: PlanKind::Agent,
        owner: None,
        owner_label: None,
        done,
        doing: u32::from(!current.is_empty()),
        total,
        added: 0,
        current: (!current.is_empty()).then(|| current.to_owned()),
    }
}

pub(in crate::mock) fn fact(minutes: i64, kind: FactKind) -> GlanceFact {
    GlanceFact {
        at: ago(minutes),
        kind,
    }
}

fn step(text: &str) -> FactKind {
    FactKind::StepDone { text: text.into() }
}

fn document(name: &str, title: &str) -> FactKind {
    FactKind::DocumentPublished {
        name: name.into(),
        title: title.into(),
    }
}

/// The plan of the lots and the audit of the big task, counted from its documents.
fn big_plans(state: &State) -> Vec<PlanCount> {
    let of = |name: &str, kind: PlanKind| {
        let doc = state.board.documents.iter();
        let doc = doc.clone().find(|d| d.summary.name == name)?;
        let counts: ItemCounts = doc.summary.counts;
        let doing = doc.items.iter().find(|i| i.status == ItemStatus::Doing);
        Some(PlanCount {
            kind,
            owner: Some(name.into()),
            owner_label: None,
            done: counts.handled() as u32,
            doing: counts.doing as u32,
            total: counts.total as u32,
            added: 0,
            current: doing.map(|i| i.title.clone()),
        })
    };
    let screen = PlanCount {
        owner: Some("lot-5".into()),
        owner_label: Some("Lot 5".into()),
        ..plan(4, 6, "Répondre aux remarques")
    };
    [
        of("plan-lots", PlanKind::Plan),
        Some(screen),
        of("audit-performance", PlanKind::Audit),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn facts_of(state: &State, card: &TaskCard) -> Facts {
    use Activity::{Checking, Editing, Exploring};
    match card.id.as_str() {
        // Two agents write, a third one asks: nothing stops.
        BIG_TASK => Facts {
            said: Some((
                "lot-5",
                "Le menu arrive après la page, je réponds maintenant aux remarques.",
                2,
            )),
            actions: vec![
                ("lot-5", action("Edit", Editing, "src/app/menu.tsx", 2)),
                (
                    "lot-5-relecture",
                    action("Read", Exploring, "src/app/main.tsx", 1),
                ),
            ],
            tests: failed(3, 418, 9),
            plans: big_plans(state),
            files: Some(23),
            facts: vec![
                fact(124, document("compte-rendu-lot-4", "Compte rendu du lot 4")),
                fact(130, step("Fusionner le lot 4")),
            ],
        },
        // Goes in circles: see `alert-azure-circles`.
        "t-azure" => Facts {
            said: Some((
                "dev-1",
                "La liste des tickets se charge. La lecture d'un ticket sans titre échoue encore.",
                29,
            )),
            actions: vec![
                ("dev-1", action("Bash", Checking, "cargo test azure::", 2)),
                ("dev-2", action("Edit", Editing, "src/champs.rs", 7)),
            ],
            tests: failed(1, 213, 3),
            plans: vec![plan(2, 7, "Champs du ticket")],
            files: Some(9),
            facts: vec![
                fact(3, FactKind::TestsFailed { failed: Some(1) }),
                fact(11, FactKind::TestsFailed { failed: Some(1) }),
                fact(26, step("Lire la liste des tickets")),
            ],
        },
        // The tests passed, then files changed; its plan grew.
        "t-quota" => Facts {
            said: Some((
                "dev-1",
                "Le quota restant s'affiche. Je relis son calcul avant de finir.",
                26,
            )),
            actions: vec![("dev-1", action("Edit", Editing, "src/quota_bar.rs", 12))],
            tests: passed(212, 30, 3),
            plans: vec![PlanCount {
                added: 3,
                ..plan(3, 9, "Barre du bas")
            }],
            files: Some(5),
            facts: vec![
                fact(27, step("Lire le quota du compte")),
                fact(30, FactKind::TestsPassed { count: Some(212) }),
            ],
        },
        // The tests pass again; no agent announced a plan.
        "t-mails" => Facts {
            said: Some(("dev-1", "Je traduis le dernier e-mail, celui du rappel.", 9)),
            actions: vec![(
                "dev-1",
                action("Read", Exploring, "src/emails/rappel.html", 1),
            )],
            tests: passed(96, 4, 0),
            files: Some(6),
            facts: vec![
                fact(4, FactKind::TestsPassed { count: Some(96) }),
                fact(10, FactKind::TestsFailed { failed: Some(2) }),
                fact(
                    12,
                    FactKind::PointDone {
                        number: 1,
                        text: "Le nom de l'inscrit manque dans l'objet".into(),
                    },
                ),
            ],
            ..Facts::default()
        },
        // An urgent decision: the agent stops until the human answers.
        "t-dates" => Facts {
            said: Some((
                "dev-1",
                "La migration des 3 colonnes est écrite. Il reste à l'essayer sur la base de test.",
                3,
            )),
            plans: vec![plan(2, 5, "Essayer la migration")],
            files: Some(4),
            facts: vec![fact(3, step("Écrire la migration"))],
            ..Facts::default()
        },
        // Reads, and changes nothing before the human said yes.
        "t-schema" => Facts {
            said: Some(("dev-1", "Le plan est écrit, en 4 étapes.", 9)),
            plans: vec![PlanCount {
                kind: PlanKind::Recipe,
                ..plan(1, 7, "validation-plan")
            }],
            files: Some(0),
            ..Facts::default()
        },
        "t-csv" => Facts {
            said: Some((
                "dev-1",
                "L'export marche. Il me manque l'heure à écrire dans le fichier.",
                7,
            )),
            plans: vec![plan(1, 5, "Dates du fichier")],
            files: Some(2),
            facts: vec![fact(8, step("Écrire les colonnes"))],
            ..Facts::default()
        },
        "t-cache" => Facts {
            said: Some((
                "dev-1",
                "Le cache se vide, mais deux tests ne passent plus.",
                12,
            )),
            tests: failed(2, 57, 11),
            plans: vec![plan(2, 3, "Tests du cache")],
            files: Some(3),
            facts: vec![fact(11, FactKind::TestsFailed { failed: Some(2) })],
            ..Facts::default()
        },
        // Five points handled by the agent, to check by the human.
        "t-theme" => Facts {
            said: Some((
                "dev-1",
                "Les 14 écrans suivent le thème. Les graphiques gardent un fond blanc.",
                26,
            )),
            tests: passed(148, 27, 2),
            plans: vec![plan(6, 6, "")],
            files: Some(14),
            facts: vec![
                fact(27, FactKind::TestsPassed { count: Some(148) }),
                fact(
                    31,
                    FactKind::PointDone {
                        number: 5,
                        text: "Le lien actif se voit mal".into(),
                    },
                ),
            ],
            ..Facts::default()
        },
        "t-perf" => Facts {
            said: Some((
                "dev-1",
                "Le kanban se charge deux fois plus vite. Il reste le tri.",
                55,
            )),
            tests: failed(3, 212, 53),
            plans: vec![plan(3, 5, "Tri des cartes")],
            files: Some(7),
            ..Facts::default()
        },
        // Stopped with two points nobody took.
        "t-sync" => Facts {
            said: Some((
                "dev-1",
                "Les tickets Jira sont lus. Je commence la comparaison avec les nôtres.",
                96,
            )),
            plans: vec![plan(2, 5, "Comparer les tickets")],
            files: Some(3),
            facts: vec![fact(98, step("Lire les tickets"))],
            ..Facts::default()
        },
        // Goes on by itself when the quota is back.
        "t-docs" => Facts {
            said: Some((
                "dev-1",
                "Les 12 premières routes sont décrites. Je continue avec les tâches.",
                17,
            )),
            plans: vec![plan(2, 6, "Routes des tâches")],
            files: Some(1),
            facts: vec![fact(18, step("Décrire les projets"))],
            ..Facts::default()
        },
        "t-journal" => Facts {
            said: Some((
                "dev-1",
                "Les anciens journaux se relisent sans erreur. Chaque ligne dit sa version.",
                49,
            )),
            tests: passed(212, 50, 0),
            plans: vec![plan(6, 6, "")],
            files: Some(5),
            facts: vec![
                fact(48, document("summary", "Résumé")),
                fact(50, FactKind::TestsPassed { count: Some(212) }),
            ],
            ..Facts::default()
        },
        "t-webhook" => Facts {
            said: Some((
                "dev-1",
                "Le webhook part à chaque inscription. Il réessaie 3 fois en cas d'erreur.",
                26,
            )),
            tests: passed(134, 27, 0),
            plans: vec![plan(4, 4, "")],
            files: Some(2),
            facts: vec![
                fact(25, document("summary", "Résumé")),
                fact(27, FactKind::TestsPassed { count: Some(134) }),
            ],
            ..Facts::default()
        },
        crate::mock::team::TASK if state.team.is_some() => state.team_facts(),
        id => cases::facts_of(id),
    }
}

/// Why an agent does not work, and who it waits for.
fn wait_of(state: &State, card: &TaskCard, agent: &TaskAgent) -> Option<(WaitReason, Vec<String>)> {
    let asked = |permission: bool| {
        state.decisions.iter().any(|d| {
            d.task == card.id
                && match d.body {
                    DecisionBody::Permission { .. } => permission,
                    DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => false,
                    _ => !permission,
                }
        })
    };
    if let Some(wait) = &agent.wait {
        let over = wait.reason == WaitReason::Human && !asked(false);
        return (!over).then(|| (wait.reason, wait.agents.clone()));
    }
    let reason = match (card.id.as_str(), card.status) {
        (_, Some(ExecutionStatus::PausedQuota)) => WaitReason::Quota,
        (_, Some(ExecutionStatus::Paused)) => WaitReason::Paused,
        _ if agent.status == AgentRunStatus::WaitingMessage => WaitReason::Message,
        ("t-azure", _) if agent.status == AgentRunStatus::Asleep => {
            return Some((WaitReason::Children, vec!["dev-1".into(), "dev-2".into()]));
        }
        (BIG_TASK | "t-azure", _) => return None,
        // The team says itself who waits.
        _ if state.team_agents(card).is_some() => return None,
        _ if asked(true) => WaitReason::Permission,
        _ if asked(false) => WaitReason::Human,
        _ => return None,
    };
    Some((reason, Vec::new()))
}

pub(super) fn glance(state: &State, card: &TaskCard) -> TaskGlance {
    let facts = facts_of(state, card);
    let points = state.points.get(&card.id).map_or(&[][..], Points::all);
    let execution = exec_id(card.id.as_str());
    let runs = runs_of(state, card);
    let known: Vec<&TaskAgent> = runs.iter().flat_map(|run| &run.agents).collect();
    let label = |id: &str| {
        let agent = known.iter().find(|a| a.id == id);
        agent.and_then(|a| a.label.clone())
    };
    let agents: Vec<GlanceAgent> = known
        .iter()
        .filter(|agent| agent.status.is_live())
        .map(|agent| {
            let wait = wait_of(state, card, agent);
            let action = facts.actions.iter().find(|(id, _)| *id == agent.id);
            let action = action
                .filter(|_| wait.is_none() && agent.status == AgentRunStatus::Running)
                .map(|(_, action)| action.clone());
            let since = action.as_ref().map(|a| a.started_at);
            GlanceAgent {
                execution: execution.clone(),
                id: agent.id.clone(),
                label: agent.label.clone(),
                status: agent.status,
                wait_for: wait.as_ref().map(|(_, of)| of.clone()).unwrap_or_default(),
                wait: wait.map(|(reason, _)| reason),
                since: since.or(agent.last_activity_at),
                action,
            }
        })
        .collect();
    // The chief when it works, else its child at work.
    let at_work = |a: &&GlanceAgent| a.status == AgentRunStatus::Running && a.wait.is_none();
    let lead = facts
        .said
        .and_then(|(id, ..)| agents.iter().filter(at_work).find(|a| a.id == id))
        .or_else(|| agents.iter().find(at_work))
        .or(agents.first());
    TaskGlance {
        lead: lead.map(|a| LeadAgent {
            execution: execution.clone(),
            id: a.id.clone(),
            label: a.label.clone(),
        }),
        action: lead.and_then(|a| a.action.clone()),
        said: facts.said.map(|(agent, text, minutes)| Said {
            text: text.into(),
            execution: execution.clone(),
            agent: agent.into(),
            label: label(agent),
            at: ago(minutes),
        }),
        tests: facts.tests,
        plans: facts.plans,
        points: count_points(points, |run| points::live(card, run)),
        files: facts.files.map(|count| FileCount {
            count,
            exact: true,
            at: ago(1),
        }),
        agents,
        more_agents: 0,
        facts: facts.facts,
        questions: open_questions(state, card),
        landed: None,
        last_agent_end: None,
        resumed_at: None,
        team_offered: state.team.as_ref().and_then(|t| t.offered(card)),
    }
}

/// What the documents ask and no request asks too.
fn open_questions(state: &State, card: &TaskCard) -> OpenQuestions {
    let asked: Vec<&str> = state
        .decisions
        .iter()
        .filter(|d| d.task == card.id)
        .filter_map(|d| match &d.body {
            DecisionBody::Question { text, .. } => text.trim().lines().next(),
            _ => None,
        })
        .collect();
    let documents = results::known(state, card);
    let open: Vec<&str> = documents
        .iter()
        .flat_map(|document| &document.questions)
        .filter(|q| {
            let answer = q.answer.as_ref();
            answer.is_none_or(|answer| answer.state == AnswerState::Removed)
        })
        .map(|q| q.question.text.trim())
        .filter(|text| !asked.iter().any(|asked| same_question(asked, text)))
        .collect();
    OpenQuestions {
        count: open.len() as u32,
        first: open.first().map(|text| (*text).to_owned()),
    }
}
