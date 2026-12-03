//! "Used by": what refers to an agent or an orchestration file, with the visibility rule of the
//! loader (a project definition hides the root one of the same name, inside that project).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::loader::Catalog;
use crate::model::{Orchestration, Step};

/// What refers to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UserKind {
    /// An orchestration (step agent, supervisor, allowed agent, override, `use:`).
    Orchestration,
    /// Another agent (its `fallback`).
    Agent,
    /// A project's `agents:` overrides.
    Project,
}

/// One user of an agent or orchestration file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Usage {
    pub kind: UserKind,
    /// Name of the orchestration or agent, or key of the project.
    pub name: String,
    /// Project the user lives in (`None` = root level).
    pub project: Option<String>,
    pub path: PathBuf,
}

/// The contexts of a catalog: the root level, then every project.
fn contexts(catalog: &Catalog) -> impl Iterator<Item = Option<&str>> {
    std::iter::once(None).chain(catalog.projects.keys().map(|k| Some(k.as_str())))
}

/// Project of a file, from its location in the catalog.
fn project_of(catalog: &Catalog, path: &Path) -> Option<String> {
    catalog
        .projects
        .iter()
        .find(|(_, e)| path.starts_with(&e.home_dir))
        .map(|(k, _)| k.clone())
}

/// Agent names an orchestration refers to.
pub fn agents_named_by(orch: &Orchestration) -> BTreeSet<&str> {
    fn walk<'a>(steps: &'a [Step], out: &mut BTreeSet<&'a str>) {
        for step in steps {
            match step {
                Step::Agent(s) => {
                    out.insert(&s.agent);
                }
                Step::Supervised(s) => {
                    out.insert(&s.supervisor);
                    out.extend(s.allowed_agents.iter().map(String::as_str));
                }
                Step::Loop(s) => walk(&s.steps, out),
                Step::Orchestration(s) => out.extend(s.override_.keys().map(String::as_str)),
                Step::HumanGate(_) | Step::Action(_) => {}
            }
        }
    }
    let mut out: BTreeSet<&str> = orch.overrides.keys().map(String::as_str).collect();
    walk(&orch.steps, &mut out);
    out
}

/// Orchestration names an orchestration calls (`use:`).
pub fn orchestrations_named_by(orch: &Orchestration) -> BTreeSet<&str> {
    fn walk<'a>(steps: &'a [Step], out: &mut BTreeSet<&'a str>) {
        for step in steps {
            match step {
                Step::Loop(s) => walk(&s.steps, out),
                Step::Orchestration(s) => {
                    out.insert(&s.use_);
                }
                _ => {}
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&orch.steps, &mut out);
    out
}

/// What refers to the agent defined in the file `path`.
pub fn agent_users(catalog: &Catalog, path: &Path) -> Vec<Usage> {
    let mut out = BTreeSet::new();
    for context in contexts(catalog) {
        let agents = catalog.agents_for(context);
        let Some((&name, _)) = agents.iter().find(|(_, f)| f.path == path) else {
            continue;
        };
        for (orch_name, file) in catalog.orchestrations_for(context) {
            if agents_named_by(&file.value).contains(name) {
                out.insert(Usage {
                    kind: UserKind::Orchestration,
                    name: orch_name.to_owned(),
                    project: project_of(catalog, &file.path),
                    path: file.path.clone(),
                });
            }
        }
        for (agent_name, file) in &agents {
            if file.path != path && file.value.fallback.as_deref() == Some(name) {
                out.insert(Usage {
                    kind: UserKind::Agent,
                    name: (*agent_name).to_owned(),
                    project: project_of(catalog, &file.path),
                    path: file.path.clone(),
                });
            }
        }
        if let Some(key) = context
            && let Some(entry) = catalog.projects.get(key)
            && entry.config.value.agents.contains_key(name)
        {
            out.insert(Usage {
                kind: UserKind::Project,
                name: key.to_owned(),
                project: Some(key.to_owned()),
                path: entry.config.path.clone(),
            });
        }
    }
    out.into_iter().collect()
}

/// What refers to the orchestration defined in the file `path` (other orchestrations' `use:`).
pub fn orchestration_users(catalog: &Catalog, path: &Path) -> Vec<Usage> {
    let mut out = BTreeSet::new();
    for context in contexts(catalog) {
        let orchestrations = catalog.orchestrations_for(context);
        let Some((&name, _)) = orchestrations.iter().find(|(_, f)| f.path == path) else {
            continue;
        };
        for (orch_name, file) in &orchestrations {
            if file.path != path && orchestrations_named_by(&file.value).contains(name) {
                out.insert(Usage {
                    kind: UserKind::Orchestration,
                    name: (*orch_name).to_owned(),
                    project: project_of(catalog, &file.path),
                    path: file.path.clone(),
                });
            }
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::loader::load_root;
    use std::fs;

    #[test]
    fn users_follow_visibility() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let w = |rel: &str, text: &str| {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        };
        w("agents/dev.yaml", "name: dev\nharness: claude\n");
        w(
            "agents/rev.yaml",
            "name: rev\nharness: claude\nfallback: dev\n",
        );
        w(
            "orchestrations/flow.yaml",
            "name: flow\nsteps:\n  - id: a\n    type: agent\n    agent: dev\n",
        );
        w(
            "orchestrations/outer.yaml",
            "name: outer\nsteps:\n  - id: s\n    type: orchestration\n    use: flow\n",
        );
        // Project `p` hides the root `dev` with its own.
        w(
            "projects/p/project.yaml",
            "name: P\nagents:\n  dev: { model: opus }\n",
        );
        w("projects/p/agents/dev.yaml", "name: dev\nharness: codex\n");
        let catalog = load_root(root);

        let root_dev = catalog.agents["dev"].path.clone();
        let users = agent_users(&catalog, &root_dev);
        let names: Vec<_> = users.iter().map(|u| (u.kind, u.name.as_str())).collect();
        assert_eq!(
            names,
            vec![(UserKind::Orchestration, "flow"), (UserKind::Agent, "rev")]
        );

        let project_dev = catalog.projects["p"].agents["dev"].path.clone();
        let users = agent_users(&catalog, &project_dev);
        let names: Vec<_> = users.iter().map(|u| (u.kind, u.name.as_str())).collect();
        assert!(names.contains(&(UserKind::Orchestration, "flow")));
        assert!(names.contains(&(UserKind::Project, "p")));

        let flow = catalog.orchestrations["flow"].path.clone();
        let users = orchestration_users(&catalog, &flow);
        assert_eq!(users.len(), 1);
        assert_eq!(users[0].name, "outer");
    }
}
