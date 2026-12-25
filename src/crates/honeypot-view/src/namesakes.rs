//! Projects that share a name: allowed in different groups ("dev / apis", "master / apis").

use std::collections::{BTreeMap, HashMap};

use honeypot_client::ProjectSummary;
use honeypot_core::{GroupId, ProjectId, ProjectTree};

/// Two names that differ only by their case are the same name.
fn plain(name: &str) -> String {
    name.trim().to_lowercase()
}

/// How often each name is there.
fn count<'a>(names: impl Iterator<Item = &'a String>) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for name in names {
        *counts.entry(plain(name)).or_default() += 1;
    }
    counts
}

/// The name of each project where its group is not in sight: its own; with its group when others
/// have the same; with its id when even that does not tell them apart.
pub fn full_names(projects: &[ProjectSummary], tree: &ProjectTree) -> BTreeMap<ProjectId, String> {
    let mut names: BTreeMap<ProjectId, String> =
        projects.iter().map(|p| (p.id.clone(), p.label())).collect();
    let counts = count(names.values());
    for (id, name) in &mut names {
        let group = tree.placed.get(id).and_then(|group| tree.name(group));
        if let Some(group) = group.filter(|_| counts[&plain(name)] > 1) {
            *name = format!("{group} / {name}");
        }
    }
    let counts = count(names.values());
    for (id, name) in &mut names {
        if counts[&plain(name)] > 1 {
            *name = format!("{name} ({id})");
        }
    }
    names
}

/// Is there a project of this name directly in `group` (`None`: outside the groups)?
pub fn is_taken(
    name: &str,
    group: Option<&GroupId>,
    projects: &[ProjectSummary],
    tree: &ProjectTree,
) -> bool {
    projects
        .iter()
        .any(|p| tree.placed.get(&p.id) == group && plain(&p.label()) == plain(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::ProjectGroup;

    fn project(id: &str, name: &str) -> ProjectSummary {
        ProjectSummary {
            id: id.into(),
            name: name.into(),
            repos: Vec::new(),
            folders: vec![],
            active_tasks: 0,
        }
    }

    fn tree(placed: &[(&str, &str)]) -> ProjectTree {
        let mut tree = ProjectTree::default();
        for (project, group) in placed {
            let record = ProjectGroup {
                name: (*group).into(),
                parent: None,
            };
            tree.groups.insert(GroupId::from(*group), record);
            tree.placed
                .insert(ProjectId::from(*project), GroupId::from(*group));
        }
        tree
    }

    #[test]
    fn only_namesakes_say_their_group() {
        let projects = [
            project("apis", "apis"),
            project("apis-2", "Apis"),
            project("db", "db"),
        ];
        let tree = tree(&[("apis", "dev"), ("apis-2", "master"), ("db", "dev")]);
        let names: Vec<String> = full_names(&projects, &tree).into_values().collect();
        assert_eq!(names, ["dev / apis", "master / Apis", "db"]);
    }

    #[test]
    fn namesakes_in_the_same_place_say_their_id() {
        let projects = [project("apis", "apis"), project("apis-2", "apis")];
        let names = full_names(&projects, &ProjectTree::default());
        let names: Vec<String> = names.into_values().collect();
        assert_eq!(names, ["apis (apis)", "apis (apis-2)"]);
    }

    #[test]
    fn a_name_is_taken_in_one_group_only() {
        let projects = [project("apis", "apis")];
        let tree = tree(&[("apis", "dev"), ("other", "master")]);
        let taken = |name, group: Option<&str>| {
            is_taken(name, group.map(GroupId::from).as_ref(), &projects, &tree)
        };
        assert!(taken(" APIS", Some("dev")));
        assert!(!taken("apis", Some("master")));
        assert!(!taken("apis", None));
    }
}
