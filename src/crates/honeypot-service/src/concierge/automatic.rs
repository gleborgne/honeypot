//! The concierge of a root folder without `agents/concierge.yaml` (spec §17 "Without a file"):
//! nobody has to turn it on. Nothing is written to the root folder.

use honeypot_config::model::AgentDef;
use honeypot_config::{Catalog, templates};
use honeypot_core::HarnessKind;
use honeypot_core::concierge::several_tasks_moved;
use honeypot_core::roles::FallbackReason;
use jiff::Timestamp;

use crate::core::Core;

/// Those it may run on, the preferred one first. The fake harness needs a file that names it.
const HARNESSES: [HarnessKind; 4] = [
    HarnessKind::Claude,
    HarnessKind::Codex,
    HarnessKind::Opencode,
    HarnessKind::Pi,
];

/// Its definition: on the first harness ready to work. `None`: there is none.
pub(super) fn definition(core: &Core, catalog: &Catalog) -> Option<AgentDef> {
    let registry = core.accounts.harnesses();
    let chosen = choose(
        |kind| runs_an_agent(catalog, kind),
        |kind| core.unusable(kind),
        |kind| registry.get(kind).is_some_and(|h| h.is_installed()),
    )?;
    templates::built_in_concierge(chosen)
}

/// The tasks go to nobody the human does not already work with.
fn runs_an_agent(catalog: &Catalog, kind: HarnessKind) -> bool {
    let of_projects = catalog.projects.values().flat_map(|p| p.agents.values());
    let mut agents = catalog.agents.values().chain(of_projects);
    agents.any(|agent| agent.value.harness == kind)
}

/// The first harness that can work now, else one that only waits for its quota.
fn choose(
    used: impl Fn(HarnessKind) -> bool,
    unusable: impl Fn(HarnessKind) -> Option<FallbackReason>,
    installed: impl Fn(HarnessKind) -> bool,
) -> Option<HarnessKind> {
    let mut waiting = None;
    for kind in HARNESSES.into_iter().filter(|kind| used(*kind)) {
        match unusable(kind) {
            None if installed(kind) => return Some(kind),
            Some(FallbackReason::NoQuota) if waiting.is_none() && installed(kind) => {
                waiting = Some(kind);
            }
            _ => {}
        }
    }
    waiting
}

/// Whether the digest of the day, due at `slot`, is worth a wake-up nobody asked for.
pub(super) fn worth_a_digest(core: &Core, since: Timestamp, slot: Timestamp) -> bool {
    let board = core.board();
    let tasks = board.tasks.values().map(|record| {
        let runs = record.executions.iter().filter_map(|run| {
            let last = core.read_exec(&run.execution, |state| state.updated_at)??;
            Some((run.created_at, last))
        });
        runs.collect::<Vec<_>>()
    });
    several_tasks_moved(tasks, since, slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: HarnessKind = HarnessKind::Claude;
    const CODEX: HarnessKind = HarnessKind::Codex;

    #[test]
    fn it_runs_on_the_first_harness_that_can_work() {
        let all = |_| true;
        let fine = |_| None;
        assert_eq!(choose(all, fine, all), Some(CLAUDE));
        assert_eq!(choose(all, fine, |k| k == CODEX), Some(CODEX));
        assert_eq!(choose(all, fine, |_| false), None);
        // Never on one the human gave no work to.
        assert_eq!(choose(|k| k == CODEX, fine, all), Some(CODEX));
        assert_eq!(choose(|_| false, fine, all), None);
    }

    #[test]
    fn an_empty_account_waits_only_when_no_other_can_work() {
        let all = |_| true;
        let empty = |k| (k == CLAUDE).then_some(FallbackReason::NoQuota);
        assert_eq!(choose(all, empty, all), Some(CODEX));
        assert_eq!(choose(|k| k == CLAUDE, empty, all), Some(CLAUDE));
        let nobody = |_| Some(FallbackReason::NoAccount);
        assert_eq!(choose(all, nobody, all), None);
    }

    #[test]
    fn each_harness_has_a_definition_without_tools() {
        for kind in HARNESSES {
            assert!(kind.runs_concierge(), "{kind}");
            let def = templates::built_in_concierge(kind);
            assert_eq!(def.and_then(|d| d.tools.allow), Some(Vec::new()), "{kind}");
        }
    }
}
