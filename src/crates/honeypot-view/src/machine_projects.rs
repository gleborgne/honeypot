//! The same project on several machines: two copies with the same online repositories. Its name
//! says nothing when git does; it is all there is with a machine that does not say its
//! repositories.

use std::collections::{BTreeMap, BTreeSet};

use honeypot_client::ProjectSummary;
use honeypot_core::code::{ProjectOrigins, RepoOrigin};
use honeypot_core::{MachineId, ProjectId};
use honeypot_i18n::{tr, trf};

/// The projects of one machine.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub projects: &'a [ProjectSummary],
    /// Empty while the machine did not say.
    pub origins: &'a [ProjectOrigins],
    pub names: &'a BTreeMap<ProjectId, String>,
}

impl<'a> Known<'a> {
    fn repos(&self, project: &ProjectId) -> Option<&'a [RepoOrigin]> {
        let found = self.origins.iter().find(|o| o.project == *project)?;
        Some(&found.repos)
    }

    /// Its online repositories. `None`: the machine did not say.
    fn online(&self, project: &ProjectId) -> Option<BTreeSet<String>> {
        let origins = self
            .repos(project)?
            .iter()
            .filter_map(|r| r.origin.as_ref());
        Some(origins.map(|origin| origin.to_lowercase()).collect())
    }

    fn name(&self, project: &ProjectId) -> String {
        let name = self.names.get(project).cloned();
        name.unwrap_or_else(|| project.to_string())
    }
}

/// The copy `to` has of a project of `from`.
pub fn twin(project: &ProjectId, from: Known, to: Known) -> Option<ProjectId> {
    let ours = from.online(project);
    let mut by_name = None;
    let mut best: Option<((bool, bool, usize), &ProjectId)> = None;
    for other in &to.projects.iter().map(|p| &p.id).collect::<Vec<_>>() {
        let (Some(ours), Some(theirs)) = (&ours, to.online(other)) else {
            by_name = by_name.or((*other == project).then_some(*other));
            continue;
        };
        // One may lack a repository the other has.
        let same = ours.is_subset(&theirs) || theirs.is_subset(ours);
        let common = ours.intersection(&theirs).count();
        let rank = (*ours == theirs, *other == project, common);
        if same && common > 0 && best.is_none_or(|(known, _)| rank > known) {
            best = Some((rank, other));
        }
    }
    best.map(|(_, id)| id).or(by_name).cloned()
}

/// The projects chosen on `from`, as `to` knows those it has.
pub fn same_projects(chosen: &[ProjectId], from: Known, to: Known) -> Vec<ProjectId> {
    let mut out: Vec<ProjectId> = Vec::new();
    for id in chosen.iter().filter_map(|id| twin(id, from, to)) {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// A line of the table of the projects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its id on this computer, when it is here.
    pub home: Option<ProjectId>,
    pub name: String,
    /// Where it is online.
    pub online: Vec<String>,
    /// What stands there when it is nowhere online, or when nobody said.
    pub no_online: String,
    pub note: Option<String>,
    /// `None`: this computer.
    pub machines: Vec<Option<MachineId>>,
}

/// Every project once, those of this computer first.
pub fn rows(home: Known, away: &[(MachineId, Known)]) -> Vec<Row> {
    struct Found<'a> {
        id: ProjectId,
        from: Known<'a>,
        online: BTreeSet<String>,
        machines: Vec<Option<MachineId>>,
    }
    let mut found: Vec<Found> = Vec::new();
    let all = away.iter().map(|(id, known)| (Some(id.clone()), *known));
    for (machine, known) in std::iter::once((None, home)).chain(all) {
        let mut placed = BTreeSet::new();
        for row in &mut found {
            let same = twin(&row.id, row.from, known).filter(|id| !placed.contains(id));
            if let Some(id) = same {
                row.online.extend(known.online(&id).unwrap_or_default());
                row.machines.push(machine.clone());
                placed.insert(id);
            }
        }
        for project in known.projects.iter().filter(|p| !placed.contains(&p.id)) {
            found.push(Found {
                id: project.id.clone(),
                from: known,
                online: known.online(&project.id).unwrap_or_default(),
                machines: vec![machine.clone()],
            });
        }
    }
    let mut names = BTreeSet::new();
    let row = |found: Found| {
        let repos = found.from.repos(&found.id);
        let name = found.from.name(&found.id);
        let known_name = !names.insert(name.clone());
        let offline: Vec<&str> = (repos.into_iter().flatten())
            .filter(|repo| repo.origin.is_none())
            .map(|repo| repo.name.as_str())
            .collect();
        let note = if known_name {
            Some(tr("ui.machines.projects.same_name"))
        } else if repos.is_none() {
            Some(tr("ui.machines.projects.unsaid"))
        } else if found.online.is_empty() {
            Some(tr("ui.machines.projects.own"))
        } else if offline.is_empty() {
            None
        } else {
            let args = [
                ("n", offline.len().to_string()),
                ("repos", offline.join(", ")),
            ];
            Some(trf("ui.machines.projects.offline", &args))
        };
        Row {
            home: (found.machines[0].is_none()).then_some(found.id),
            name,
            online: found.online.into_iter().collect(),
            no_online: tr(match repos {
                Some(_) => "ui.machines.projects.none",
                None => "ui.machines.page.unknown",
            }),
            note,
            machines: found.machines,
        }
    };
    found.into_iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine whose projects have these repositories (`name` or `name=origin`).
    struct Machine {
        projects: Vec<ProjectSummary>,
        origins: Vec<ProjectOrigins>,
        names: BTreeMap<ProjectId, String>,
    }

    fn machine(projects: &[(&str, &[&str])]) -> Machine {
        let repo = |text: &&str| {
            let (name, origin) = text.split_once('=').unwrap_or((text, ""));
            RepoOrigin {
                name: name.into(),
                origin: (!origin.is_empty()).then(|| origin.into()),
            }
        };
        Machine {
            projects: (projects.iter())
                .map(|(id, repos)| ProjectSummary {
                    id: ProjectId::from(*id),
                    name: (*id).into(),
                    folders: Default::default(),
                    active_tasks: 0,
                    repos: repos.iter().map(|r| repo(r).name).collect(),
                })
                .collect(),
            origins: (projects.iter())
                .map(|(id, repos)| ProjectOrigins {
                    project: ProjectId::from(*id),
                    repos: repos.iter().map(repo).collect(),
                })
                .collect(),
            names: BTreeMap::new(),
        }
    }

    impl Machine {
        fn known(&self) -> Known<'_> {
            Known {
                projects: &self.projects,
                origins: &self.origins,
                names: &self.names,
            }
        }

        /// Its service does not say its repositories.
        fn older(mut self) -> Self {
            self.origins.clear();
            self
        }
    }

    fn found(from: &Machine, id: &str, to: &Machine) -> Option<String> {
        twin(&id.into(), from.known(), to.known()).map(|id| id.to_string())
    }

    #[test]
    fn the_online_address_makes_the_same_project() {
        let pc = machine(&[
            ("web", &["site=github.com/acme/Site"]),
            ("api", &["api=github.com/acme/api"]),
            ("notes", &["notes"]),
        ]);
        let there = machine(&[
            ("site-web", &["code=github.com/acme/site"]),
            ("api", &["api=github.com/other/api"]),
            ("notes", &["notes"]),
        ]);
        assert_eq!(found(&pc, "web", &there).as_deref(), Some("site-web"));
        assert_eq!(found(&there, "site-web", &pc).as_deref(), Some("web"));
        // The same name proves nothing once git says something else, or nothing.
        assert_eq!(found(&pc, "api", &there), None);
        assert_eq!(found(&pc, "notes", &there), None);
        let chosen = ["web", "api"].map(ProjectId::from);
        let kept = same_projects(&chosen, pc.known(), there.known());
        assert_eq!(kept, [ProjectId::from("site-web")]);
    }

    #[test]
    fn a_machine_that_does_not_say_is_believed_on_the_name() {
        let pc = machine(&[("web", &["site=github.com/acme/site"]), ("notes", &["n"])]);
        let older = machine(&[("web", &["site"]), ("notes", &["n"])]).older();
        assert_eq!(found(&pc, "web", &older).as_deref(), Some("web"));
        assert_eq!(found(&older, "notes", &pc).as_deref(), Some("notes"));
    }

    #[test]
    fn the_closest_copy_wins() {
        let both: &[&str] = &["a=h/a", "b=h/b"];
        let pc = machine(&[("app", both)]);
        let there = machine(&[("app", &["a=h/a"]), ("full", both), ("c", &["c=h/c"])]);
        assert_eq!(found(&pc, "app", &there).as_deref(), Some("full"));
        // They share one, and each has one of its own: two projects.
        let other = machine(&[("app", &["a=h/a", "c=h/c"])]);
        assert_eq!(found(&pc, "app", &other), None);
        let part = machine(&[("app", &["a=h/a"])]);
        assert_eq!(found(&pc, "app", &part).as_deref(), Some("app"));
    }

    #[test]
    fn each_project_is_one_line() {
        honeypot_i18n::set_locale("en");
        let pc = machine(&[
            ("web", &["site=h/site", "tools"]),
            ("notes", &["notes"]),
            ("old", &["old=h/old"]),
        ]);
        let tower = machine(&[
            ("site-web", &["site=h/site"]),
            ("notes", &["notes"]),
            ("infra", &["infra=h/infra"]),
        ]);
        let silent = machine(&[("infra", &["infra=h/infra"])]);
        let away = [
            ("tower".into(), tower.known()),
            ("laptop".into(), silent.known()),
        ];
        let rows = rows(pc.known(), &away);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["web", "notes", "old", "notes", "infra"]);
        let on = |ix: usize| -> Vec<Option<&str>> {
            let machines = rows[ix].machines.iter();
            machines
                .map(|m| m.as_ref().map(MachineId::as_str))
                .collect()
        };
        assert_eq!(on(0), [None, Some("tower")]);
        assert_eq!(on(1), [None]);
        assert_eq!(on(3), [Some("tower")]);
        assert_eq!(on(4), [Some("tower"), Some("laptop")]);
        assert!(rows[0].note.as_ref().unwrap().contains("tools"));
        assert!(rows[1].online.is_empty() && rows[1].note != rows[3].note);
        assert_eq!((&rows[2].note, &rows[4].home), (&None, &None));
    }
}
