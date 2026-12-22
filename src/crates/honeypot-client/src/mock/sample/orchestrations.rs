//! The demo orchestrations.

use super::*;

fn os(id: &str, kind: StepKind, detail: &str) -> OrchStep {
    OrchStep {
        id: id.into(),
        kind,
        detail: detail.into(),
    }
}

pub(in crate::mock) fn sample_orchestrations() -> Vec<OrchestrationSummary> {
    use StepKind::*;
    vec![
        OrchestrationSummary {
            id: "feature-standard".into(),
            scope: Scope::Global,
            file: "orchestrations/feature-standard.yaml".into(),
            description: "Pour une nouvelle fonction : on écrit la spec, tu valides le plan, plusieurs agents codent, un relecteur cherche les failles, tu relis, puis PR.".into(),
            steps: vec![
                os("spec", Agent, "analyste"),
                os("validation-plan", HumanGate, "review"),
                os("implementation", Supervised, "3 agents"),
                os("review", Loop, "max 3"),
                os("relecture-humaine", HumanGate, "review"),
                os("push", Action, "git.push"),
                os("pr", Action, "pr.create"),
            ],
            yaml: "name: feature-standard\nsteps:\n  - id: spec\n    type: agent\n    agent: analyste\n    outputs: [plan.md]\n  - id: validation-plan\n    type: human_gate\n    kind: review\n    show: [plan.md]\n    on_reject: { goto: spec }\n  - id: implementation\n    type: supervised\n    supervisor: superviseur\n    workers: { count: 3, agent: dev }\n    on_error: ask_human\n  - id: review\n    type: loop\n    max_iterations: 3\n    until: { artifact: { name: review, field: verdict, equals: ok } }\n  - id: relecture-humaine\n    type: human_gate\n    kind: review\n    show: [summary.md, execution.diff]\n    on_reject: { goto: implementation, rollback: true }\n  - id: push\n    type: action\n    run: git.push\n  - id: pr\n    type: action\n    run: pr.create".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "bugfix".into(),
            scope: Scope::Global,
            file: "orchestrations/bugfix.yaml".into(),
            description: "Pour un bug : un agent le reproduit avec un test, le corrige, puis tu relis.".into(),
            steps: vec![
                os("reproduire", Agent, "dev"),
                os("corriger", Agent, "dev"),
                os("tests", Action, "project.test"),
                os("relecture-humaine", HumanGate, "review"),
                os("pr", Action, "pr.create"),
            ],
            yaml: "name: bugfix\nsteps:\n  - id: reproduire\n    type: agent\n    agent: dev\n    prompt: Écris un test qui échoue à cause du bug.\n  - id: corriger\n    type: agent\n    agent: dev\n  - id: tests\n    type: action\n    run: project.test\n    on_error: { retry: 2 }\n  - id: relecture-humaine\n    type: human_gate\n    kind: review\n  - id: pr\n    type: action\n    run: pr.create".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "exploration".into(),
            scope: Scope::Project,
            file: ".honeypot/orchestrations/exploration.yaml".into(),
            description: "Pour une question : un agent cherche, un rapporteur écrit un rapport. Le code ne change pas.".into(),
            steps: vec![os("recherche", Agent, "chercheur"), os("rapport", Agent, "rapporteur"), os("lecture", HumanGate, "question")],
            yaml: "name: exploration\nsteps:\n  - id: recherche\n    type: agent\n    agent: chercheur\n    permissions: read_only\n  - id: rapport\n    type: agent\n    agent: rapporteur\n    outputs: [summary.md]\n  - id: lecture\n    type: human_gate\n    kind: question".into(),
            valid: true,
        },
        OrchestrationSummary {
            id: "surveiller-ci".into(),
            scope: Scope::Project,
            file: ".honeypot/orchestrations/surveiller-ci.yaml".into(),
            description: "Après une PR : HoneyPot surveille la CI et lance un agent pour corriger si elle échoue.".into(),
            steps: vec![os("attendre-ci", Action, "ci.wait"), os("corriger-ci", Loop, "max 3"), os("prévenir", HumanGate, "question")],
            yaml: "name: surveiller-ci\nsteps:\n  - id: attendre-ci\n    type: action\n    run: ci.wait\n    outputs: [ci_logs]\n  - id: corriger-ci\n    type: loop\n    max_iterations: 3\n    until: { artifact: { name: ci_logs, field: status, equals: success } }\n  - id: prévenir\n    type: human_gate\n    kind: question".into(),
            valid: true,
        },
    ]
}
