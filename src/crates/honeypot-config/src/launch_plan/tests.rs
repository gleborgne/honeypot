use super::*;
use crate::{load_root, resolve};

/// The recipe `main` of a small root folder, next to the recipe `child`.
fn recipe(main: &str, child: &str) -> ResolvedOrchestration {
    let dir = tempfile::tempdir().unwrap();
    for (file, text) in [
        ("agents/a.yaml", "name: a\nharness: fake\n".to_owned()),
        (
            "projects/p/project.yaml",
            "name: P\nrepos: [{ name: app, path: ./app }]\n".to_owned(),
        ),
        ("orchestrations/main.yaml", format!("name: main\n{main}")),
        ("orchestrations/child.yaml", format!("name: child\n{child}")),
    ] {
        let path = dir.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    resolve(&load_root(dir.path()), "p", "main").unwrap()
}

const CHILD: &str = "
outputs: [notes.md]
steps:
  - { id: work, type: agent, agent: a }
  - { id: check, type: human_gate, kind: review }
  - { id: write, type: agent, agent: a, output: notes.md }
  - { id: push, type: action, action: git_push }
";

const NESTED: &str = "
steps:
  - { id: plan, type: agent, agent: a }
  - { id: deliver, type: orchestration, use: child }
  - { id: pr, type: action, action: create_pr, repo: app }
";

fn ids(resolved: &ResolvedOrchestration) -> Vec<String> {
    resolved.launch_steps().into_iter().map(|s| s.id).collect()
}

#[test]
fn the_plan_unfolds_the_nested_recipes() {
    let resolved = recipe(NESTED, CHILD);
    let steps = resolved.launch_steps();
    let seen: Vec<(&str, u32)> = steps.iter().map(|s| (s.id.as_str(), s.depth)).collect();
    assert_eq!(
        seen,
        [
            ("plan", 0),
            ("deliver", 0),
            ("deliver.work", 1),
            ("deliver.check", 1),
            ("deliver.write", 1),
            ("deliver.push", 1),
            ("pr", 0),
        ]
    );
    let name = "child".to_owned();
    assert_eq!(steps[1].kind, LaunchStepKind::Recipe { name });
    assert_eq!(steps[6].kind, LaunchStepKind::CreatePr);
    assert_eq!(steps[6].repo.as_deref(), Some("app"));
    assert_eq!(resolved.working_agents().len(), 3);
    let json = serde_json::to_value(&steps[0]).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "id": "plan", "depth": 0, "kind": "agent", "agent": "a" })
    );
}

#[test]
fn a_plan_cut_in_a_nested_recipe_leaves_out_the_rest_of_both() {
    let resolved = recipe(NESTED, CHILD);
    let end = resolved.last_review_before("pr").unwrap();
    assert_eq!(end.at, "deliver.check");
    assert_eq!(end.omitted, ["deliver.write", "deliver.push", "pr"]);

    let (short, same) = resolved.ending_at(&end.at).unwrap();
    assert_eq!(same, end);
    assert_eq!(
        ids(&short),
        ["plan", "deliver", "deliver.work", "deliver.check"]
    );
    assert!(short.verify_hash());
    assert_ne!(short.hash, resolved.hash);
    // `notes.md` is written by a step left out: asking for it would fail the run.
    let ResolvedStep::Orchestration(deliver) = &short.root.steps[1] else {
        panic!("a nested recipe");
    };
    assert!(deliver.scope.outputs.is_empty());
}

#[test]
fn the_end_is_the_last_review_before_the_step() {
    let text = "
steps:
  - { id: a1, type: agent, agent: a }
  - { id: first, type: human_gate, kind: review }
  - { id: ask, type: human_gate, kind: question }
  - { id: a2, type: agent, agent: a }
  - { id: second, type: human_gate, kind: review, on_reject: { goto: a2 } }
  - { id: push, type: action, action: git_push }
  - { id: third, type: human_gate, kind: review }
";
    let resolved = recipe(text, CHILD);
    let end = resolved.last_review_before("push").unwrap();
    assert_eq!(end.at, "second");
    assert_eq!(end.omitted, ["push", "third"]);
    // A question approves nothing, and no review comes before the first one.
    assert!(resolved.ending_at("ask").is_none());
    assert!(resolved.ending_at("nowhere").is_none());
    assert!(resolved.last_review_before("a1").is_none());
}

#[test]
fn a_review_that_does_not_close_the_run_is_no_end() {
    // In a loop, which may stop without asking.
    let looped = "
steps:
  - { id: first, type: human_gate, kind: review }
  - id: again
    type: loop
    max_iterations: 3
    steps:
      - { id: work, type: agent, agent: a }
      - { id: look, type: human_gate, kind: review }
  - { id: push, type: action, action: git_push }
";
    let resolved = recipe(looped, CHILD);
    assert_eq!(ids(&resolved), ["first", "again", "work", "look", "push"]);
    assert!(resolved.ending_at("look").is_none());
    assert_eq!(resolved.last_review_before("push").unwrap().at, "first");

    // A step that stays jumps over the end.
    let jumps = "
steps:
  - { id: work, type: agent, agent: a, on_error: { goto: rescue } }
  - { id: look, type: human_gate, kind: review }
  - { id: push, type: action, action: git_push }
  - { id: rescue, type: agent, agent: a }
";
    assert!(recipe(jumps, CHILD).last_review_before("push").is_none());
}
