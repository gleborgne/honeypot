//! What an answer, or a start, sets off outside the PC before the human is asked again: the
//! recipe is walked from the step that asks, or from the first one, to the next gates. When in
//! doubt, more is said rather than less.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::{Path, State};
use honeypot_config::model::{ActionKind, ExitCondition, GateKind, OnError, OnReject};
use honeypot_config::resolve::ResolvedStep;
use honeypot_config::{Catalog, ResolvedOrchestration, SINGLE_AGENT_PREFIX, Severity};
use honeypot_core::answered::{AnswerEffects, LaunchEffects, OutwardAction};
use honeypot_core::projection::PendingKind;
use honeypot_core::{HumanRequestKind, ProjectId, RequestId};

use super::catalog::check_project;
use super::executions::{add_linked_repos, lookup, resolve};
use super::tasks::TaskPath;
use super::{execution_id, project_id};
use crate::AppState;
use crate::error::{ApiError, ApiResult};

/// `GET /executions/{execution}/requests/{request}/effects`.
pub async fn get(
    State(state): State<AppState>,
    Path((execution, request)): Path<(String, String)>,
) -> ApiResult<Json<AnswerEffects>> {
    let (_, run) = lookup(&state.core, &execution_id(execution))?;
    let request = RequestId::from(request);
    let pending = run.pending.get(&request).ok_or_else(|| {
        ApiError::not_found("unknown_request", format!("no pending request {request}"))
    })?;
    match &pending.kind {
        // The answer goes to an agent at work: it opens no gate by itself.
        PendingKind::Permission { .. }
        | PendingKind::Human {
            kind: HumanRequestKind::AskHuman,
            ..
        } => return Ok(Json(AnswerEffects::default())),
        PendingKind::Human { .. } => {}
    }
    let plan: ResolvedOrchestration =
        serde_json::from_value(run.resolved_config.clone()).map_err(ApiError::internal)?;
    of_step(&plan.root.steps, pending.step.as_str())
        .map(Json)
        .ok_or_else(|| ApiError::internal(format!("step {} is not in the recipe", pending.step)))
}

/// `GET /projects/{project}/launch-effects`: for each recipe of the project, and for each of its
/// agents alone, in a task that has no other project.
pub async fn of_launches(
    State(state): State<AppState>,
    Path(project): Path<String>,
) -> ApiResult<Json<BTreeMap<String, LaunchEffects>>> {
    let catalog = state.core.catalog();
    check_project(&catalog, Some(&project))?;
    Ok(Json(launches(&catalog, &project_id(project), &[])))
}

/// `GET /tasks/{task}/launch-effects`: the same, of the plans a start of this task would run.
pub async fn of_task_launches(
    State(state): State<AppState>,
    Path(path): Path<TaskPath>,
) -> ApiResult<Json<BTreeMap<String, LaunchEffects>>> {
    let board = path.board(&state.core)?;
    let record = path.find(&board)?;
    let project = path.run_project(record)?;
    let catalog = state.core.catalog();
    check_project(&catalog, Some(project.as_str()))?;
    Ok(Json(launches(&catalog, &project, &record.projects)))
}

/// One that cannot be read is left out: it could not start either.
fn launches(
    catalog: &Catalog,
    project: &ProjectId,
    linked: &[ProjectId],
) -> BTreeMap<String, LaunchEffects> {
    let effects = |name: &str| {
        let mut plan = resolve(catalog, project, name).ok()?;
        add_linked_repos(catalog, project, linked, &mut plan);
        Some(LaunchEffects {
            revision: plan.revision(),
            actions: of_launch(&plan.root.steps),
            steps: plan.root.steps.len(),
            ..LaunchEffects::default()
        })
    };
    let wrong = |path: &std::path::Path| {
        let mut found = catalog.diagnostics.iter();
        found.any(|d| d.severity == Severity::Error && d.path == path)
    };
    let recipes = catalog.orchestrations_for(Some(project.as_str()));
    let recipes = recipes.into_iter().filter(|(_, file)| !wrong(&file.path));
    let recipes = recipes.filter_map(|(name, file)| {
        let description = file.value.description.clone().unwrap_or_default();
        let effects = LaunchEffects {
            description,
            ..effects(name)?
        };
        Some((name.to_owned(), effects))
    });
    let agents = catalog.agents_for(Some(project.as_str())).into_iter();
    let agents = agents.filter_map(|(name, file)| {
        let name = format!("{SINGLE_AGENT_PREFIX}{name}");
        let effects = LaunchEffects {
            harness: Some(file.value.harness),
            model: file.value.model.clone(),
            ..effects(&name)?
        };
        Some((name, effects))
    });
    recipes.chain(agents).collect()
}

fn of_launch(steps: &[ResolvedStep]) -> Vec<OutwardAction> {
    if steps.is_empty() {
        return Vec::new();
    }
    let mut map = Map::default();
    map.add(steps, "", &[], None, None);
    // The nodes of the outer list come first.
    map.reached(&[0])
}

/// `path`: the step as the journal names it (`ship.push` for a step of a sub-recipe).
fn of_step(steps: &[ResolvedStep], path: &str) -> Option<AnswerEffects> {
    let mut map = Map::default();
    map.add(steps, "", &[], None, None);
    let place = map.places.iter().find(|place| place.path == path)?;
    let mut next = place.leaves_to.clone();
    next.extend(place.reply_fails);
    let rejected = match place.rejected {
        Rejected::GoesTo(node) => Some(node),
        Rejected::Ends | Rejected::NotAGate => None,
    };
    let rejected: Vec<usize> = rejected.into_iter().chain(place.reject_fails).collect();
    Some(AnswerEffects {
        again: map.reached(&[place.enter]),
        next: map.reached(&next),
        reject_ends: place.rejected == Rejected::Ends,
        rejected: map.reached(&rejected),
    })
}

/// Everywhere the run can be, and where it can go from there.
#[derive(Default)]
struct Map {
    nodes: Vec<Node>,
    places: Vec<Place>,
}

#[derive(Default)]
struct Node {
    does: Vec<OutwardAction>,
    /// The human is asked here: nothing in `to` runs without them.
    asks: bool,
    to: Vec<usize>,
    /// Where a failure jumps by itself, before the human is asked as well: a gate first writes
    /// the documents it shows.
    fails: Option<usize>,
}

struct Place {
    path: String,
    enter: usize,
    /// Once the step is done or skipped.
    leaves_to: Vec<usize>,
    rejected: Rejected,
    /// Where the run goes when the words of a reply, or of a refusal, cannot be written.
    reply_fails: Option<usize>,
    reject_fails: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rejected {
    Ends,
    GoesTo(usize),
    NotAGate,
}

/// The steps of one list, by name: what a `goto` can reach.
type Names = Vec<(String, usize)>;

impl Map {
    fn node(&mut self) -> usize {
        self.nodes.push(Node::default());
        self.nodes.len() - 1
    }

    /// Adds a list of steps. `outer`: the lists around it, the closest last. `after`: what follows
    /// the list. `exit`: where the loop around it ends, which it may do after any step.
    fn add(
        &mut self,
        steps: &[ResolvedStep],
        prefix: &str,
        outer: &[Names],
        after: Option<usize>,
        exit: Option<usize>,
    ) {
        let names: Names = steps
            .iter()
            .map(|step| (step.id().to_owned(), self.node()))
            .collect();
        let mut lists = outer.to_vec();
        lists.push(names.clone());
        for (at, step) in steps.iter().enumerate() {
            let enter = names[at].1;
            let next = names.get(at + 1).map(|(_, node)| *node).or(after);
            let leaves_to: Vec<usize> = next.into_iter().chain(exit).collect();
            // What follows is reached through the steps inside, when there are some.
            let mut to = leaves_to.clone();
            let path = format!("{prefix}{}", step.id());
            let mut rejected = Rejected::NotAGate;
            let fails = match on_error(step) {
                OnError::Goto(target) => Some(self.target(&lists, target)),
                OnError::Retry(_) | OnError::AskHuman => None,
            };
            let (mut reply_fails, mut reject_fails) = (None, None);
            match step {
                ResolvedStep::Agent(_) | ResolvedStep::Supervised(_) => {}
                ResolvedStep::HumanGate(gate) => {
                    self.nodes[enter].asks = true;
                    reject_fails = fails;
                    reply_fails = fails.filter(|_| gate.kind == GateKind::Question);
                    rejected = match &gate.on_reject {
                        OnReject::Abort => Rejected::Ends,
                        OnReject::Goto(target) => Rejected::GoesTo(self.target(&lists, target)),
                    };
                }
                ResolvedStep::Action(action) => match action.action {
                    ActionKind::GitPush => self.nodes[enter].does.push(OutwardAction::Push),
                    ActionKind::CreatePr => {
                        self.nodes[enter].does.push(OutwardAction::PullRequest);
                    }
                    ActionKind::RunCommand => {
                        self.nodes[enter].does.push(OutwardAction::RunCommand);
                    }
                    ActionKind::RunChecks | ActionKind::Notify | ActionKind::WaitCi => {}
                },
                ResolvedStep::Loop(inner) => {
                    let end = self.node();
                    let has_command =
                        (inner.until.iter()).any(|c| matches!(c, ExitCondition::Command(_)));
                    if has_command {
                        self.nodes[end].does.push(OutwardAction::RunCommand);
                    }
                    // Done, or one more time.
                    self.nodes[end].to = leaves_to.iter().copied().chain([enter]).collect();
                    let first = self.nodes.len();
                    self.add(&inner.steps, prefix, &lists, Some(end), Some(end));
                    to = vec![if inner.steps.is_empty() { end } else { first }];
                }
                ResolvedStep::Orchestration(sub) => {
                    // The loop around is checked after the whole sub-recipe, not after its steps.
                    let end = self.node();
                    self.nodes[end].to = leaves_to.clone();
                    // It fails after its last step when one of its documents is missing.
                    self.nodes[end].fails = fails;
                    let first = self.nodes.len();
                    // A `goto` cannot leave a sub-recipe: it fails there.
                    self.add(&sub.scope.steps, &format!("{path}."), &[], Some(end), None);
                    if !sub.scope.steps.is_empty() {
                        to = vec![first];
                    }
                }
            }
            self.nodes[enter].to = to;
            self.nodes[enter].fails = fails;
            self.places.push(Place {
                path,
                enter,
                leaves_to,
                rejected,
                reply_fails,
                reject_fails,
            });
        }
    }

    /// Where a `goto` lands: in its own list, else in the ones around it.
    fn target(&mut self, lists: &[Names], name: &str) -> usize {
        let known = (lists.iter().rev().flatten()).find(|(id, _)| id == name);
        known.map(|(_, node)| *node).unwrap_or_else(|| {
            let lost = self.node();
            self.nodes[lost].does.push(OutwardAction::Unknown);
            lost
        })
    }

    /// What is done from these nodes on, up to the next gates; each action once.
    fn reached(&self, from: &[usize]) -> Vec<OutwardAction> {
        let mut seen = vec![false; self.nodes.len()];
        let mut waiting: Vec<usize> = from.iter().rev().copied().collect();
        let mut found = Vec::new();
        while let Some(at) = waiting.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            let node = &self.nodes[at];
            for action in &node.does {
                if !found.contains(action) {
                    found.push(*action);
                }
            }
            waiting.extend(node.fails);
            if !node.asks {
                waiting.extend(node.to.iter().rev());
            }
        }
        found
    }
}

fn on_error(step: &ResolvedStep) -> &OnError {
    match step {
        ResolvedStep::Agent(s) => &s.on_error,
        ResolvedStep::HumanGate(s) => &s.on_error,
        ResolvedStep::Supervised(s) => &s.on_error,
        ResolvedStep::Loop(s) => &s.on_error,
        ResolvedStep::Action(s) => &s.on_error,
        ResolvedStep::Orchestration(s) => &s.on_error,
    }
}

#[cfg(test)]
mod tests {
    use super::OutwardAction::{PullRequest, Push, RunCommand, Unknown};
    use super::*;
    use serde_json::{Value, json};

    fn steps(list: Value) -> Vec<ResolvedStep> {
        serde_json::from_value(list).expect("steps")
    }

    fn gate(id: &str, on_reject: Value) -> Value {
        json!({ "type": "human_gate", "id": id, "kind": "review", "on_reject": on_reject })
    }

    fn action(id: &str, action: &str) -> Value {
        json!({ "type": "action", "id": id, "action": action })
    }

    fn repeat(id: &str, until: Value, inner: Value) -> Value {
        json!({
            "type": "loop", "id": id, "max_iterations": 3, "exit": "any",
            "until": until, "steps": inner, "on_error": "ask_human",
        })
    }

    fn sub(id: &str, inner: Value) -> Value {
        json!({
            "type": "orchestration", "id": id, "on_error": "ask_human",
            "scope": {
                "name": id, "description": null, "inputs": [], "outputs": [],
                "max_agents": null, "steps": inner,
            },
        })
    }

    fn of(list: Value, path: &str) -> AnswerEffects {
        of_step(&steps(list), path).expect("a known step")
    }

    #[test]
    fn a_review_lets_out_what_follows_up_to_the_next_gate() {
        let recipe = json!([
            action("build", "run_command"),
            gate("review", json!("abort")),
            action("push", "git_push"),
            action("checks", "run_checks"),
            action("pr", "create_pr"),
            gate("last", json!({ "goto": "build" })),
            action("deploy", "run_command"),
        ]);
        let review = of(recipe.clone(), "review");
        assert_eq!(review.next, [Push, PullRequest]);
        assert!(review.reject_ends && review.rejected.is_empty());
        let last = of(recipe.clone(), "last");
        assert_eq!(last.next, [RunCommand]);
        assert!(!last.reject_ends);
        assert_eq!(last.rejected, [RunCommand], "the build, then the review");
        let push = of(recipe, "push");
        assert_eq!(push.again, [Push, PullRequest]);
        assert_eq!(push.next, [PullRequest]);
    }

    #[test]
    fn a_start_sets_off_what_comes_before_the_first_gate() {
        let push = action("push", "git_push");
        let review = gate("review", json!("abort"));
        let of = |list: Value| of_launch(&steps(list));
        assert!(of(json!([])).is_empty());
        assert!(of(json!([action("checks", "run_checks"), review, push])).is_empty());
        assert_eq!(of(json!([push, review, action("pr", "create_pr")])), [Push]);
        let ship = sub("ship", json!([action("cmd", "run_command"), review]));
        assert_eq!(of(json!([ship, push])), [RunCommand]);
        let polish = repeat("polish", json!([]), json!([push, review]));
        assert_eq!(of(json!([polish])), [Push]);
        // A first step that fails may jump over the review.
        let mut checks = action("checks", "run_checks");
        checks["on_error"] = json!({ "goto": "push" });
        assert_eq!(of(json!([checks, review, push])), [Push]);
    }

    #[test]
    fn a_loop_may_end_after_any_step_or_start_again() {
        let recipe = json!([
            repeat(
                "polish",
                json!([{ "command": "make test" }]),
                json!([
                    action("first", "create_pr"),
                    gate("look", json!("abort")),
                    action("quiet", "notify"),
                ])
            ),
            action("push", "git_push"),
        ]);
        assert_eq!(
            of(recipe.clone(), "look").next,
            [RunCommand, Push, PullRequest]
        );
        let at_its_maximum = of(recipe, "polish");
        assert_eq!(at_its_maximum.next, [Push]);
        assert_eq!(at_its_maximum.again, [PullRequest, RunCommand, Push]);
    }

    #[test]
    fn a_sub_recipe_goes_on_with_what_follows_it() {
        let recipe = json!([
            sub(
                "ship",
                json!([gate("ok", json!("abort")), action("cmd", "run_command")])
            ),
            action("push", "git_push"),
        ]);
        assert_eq!(of(recipe.clone(), "ship.ok").next, [RunCommand, Push]);
        // Trying the whole sub-recipe again asks first; skipping it does not.
        assert_eq!(of(recipe.clone(), "ship").next, [Push]);
        assert!(of(recipe.clone(), "ship").again.is_empty());
        assert_eq!(of_step(&steps(recipe), "ok"), None);
    }

    #[test]
    fn a_gate_that_fails_may_jump_before_or_after_it_asks() {
        let mut review = gate("review", json!("abort"));
        review["on_error"] = json!({ "goto": "ship" });
        let recipe = |first: &Value| {
            json!([
                first,
                gate("other", json!("abort")),
                action("ship", "run_command")
            ])
        };
        // Its documents cannot be written: nobody is asked.
        assert_eq!(of_launch(&steps(recipe(&review))), [RunCommand]);
        let behind = json!([
            gate("first", json!("abort")),
            review,
            action("ship", "git_push")
        ]);
        assert_eq!(of(behind, "first").next, [Push]);

        // An approval writes nothing. The words of a refusal may not be written.
        let answered = of(recipe(&review), "review");
        assert!(answered.next.is_empty() && answered.reject_ends);
        assert_eq!(answered.rejected, [RunCommand]);
        review["kind"] = json!("question");
        assert_eq!(of(recipe(&review), "review").next, [RunCommand]);
        // It asks what to do when it fails.
        review["on_error"] = json!("ask_human");
        assert!(of_launch(&steps(recipe(&review))).is_empty());
    }

    #[test]
    fn a_sub_recipe_may_fail_after_its_last_step() {
        let mut ship = sub("ship", json!([gate("ok", json!("abort"))]));
        ship["on_error"] = json!({ "goto": "push" });
        let recipe = json!([
            ship,
            gate("last", json!("abort")),
            action("push", "git_push")
        ]);
        assert_eq!(of(recipe, "ship.ok").next, [Push], "without its documents");
    }

    #[test]
    fn a_failure_that_jumps_is_followed_too() {
        let mut checks = action("checks", "run_checks");
        checks["on_error"] = json!({ "goto": "send" });
        let recipe = json!([
            gate("review", json!({ "goto": "nowhere" })),
            checks,
            gate("other", json!("abort")),
            action("send", "git_push"),
        ]);
        let review = of(recipe, "review");
        assert_eq!(review.next, [Push]);
        assert_eq!(review.rejected, [Unknown]);
    }
}
