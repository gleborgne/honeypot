//! Learned permissions: the policy categories, learning and revoking rules.

use std::path::Path;

use super::{Candidate, RootWriter, Saved, WriteError, parse_text, read_text};
use crate::model::{AgentDef, PermissionPolicy, PermissionRule, ProjectConfig};

/// The categories of a [`PermissionPolicy`], in the order of the spec.
pub const PERMISSION_CATEGORIES: [&str; 5] = [
    "edit_files",
    "run_commands",
    "network",
    "delete_files",
    "git_push",
];

/// The field of `policy` named `category` (see [`PERMISSION_CATEGORIES`]).
pub fn policy_field_mut<'a>(
    policy: &'a mut PermissionPolicy,
    category: &str,
) -> Option<&'a mut Option<PermissionRule>> {
    Some(match category {
        "edit_files" => &mut policy.edit_files,
        "run_commands" => &mut policy.run_commands,
        "network" => &mut policy.network,
        "delete_files" => &mut policy.delete_files,
        "git_push" => &mut policy.git_push,
        _ => return None,
    })
}

/// Removes a learned rule: the whole category, or one pattern of it. `false` when there was
/// nothing to remove.
pub fn revoke_rule(policy: &mut PermissionPolicy, category: &str, pattern: Option<&str>) -> bool {
    let Some(field) = policy_field_mut(policy, category) else {
        return false;
    };
    match (field.as_mut(), pattern) {
        (None, _) => false,
        (Some(_), None) => {
            *field = None;
            true
        }
        (Some(PermissionRule::Patterns(patterns)), Some(pattern)) => {
            let before = patterns.len();
            patterns.retain(|p| p != pattern);
            let removed = patterns.len() != before;
            if patterns.is_empty() {
                *field = None;
            }
            removed
        }
        (Some(PermissionRule::Mode(_)), Some(_)) => false,
    }
}

impl RootWriter<'_> {
    /// Adds a learned rule to the project's `learned_permissions` (spec §5).
    pub fn learn_for_project(
        &self,
        key: &str,
        rule: &PermissionPolicy,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = read_text(&path)?.ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let mut config: ProjectConfig =
            parse_text(&path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?;
        config.learned_permissions = config.learned_permissions.with_learned(rule);
        let text = self.render(&path, Some(&current.text), &config)?;
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Adds a learned rule to the `learned_permissions` of the agent file at `path`.
    pub fn learn_for_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        rule: &PermissionPolicy,
    ) -> Result<Saved, WriteError> {
        self.edit_agent_file(project, path, None, |def| {
            def.learned_permissions = def.learned_permissions.with_learned(rule);
            true
        })
    }

    /// Revokes a learned rule of the project: a whole category, or one pattern of it.
    pub fn revoke_for_project(
        &self,
        key: &str,
        category: &str,
        pattern: Option<&str>,
    ) -> Result<Saved, WriteError> {
        let path = self.project_file(key);
        let current = read_text(&path)?.ok_or_else(|| WriteError::NotFound(path.clone()))?;
        let mut config: ProjectConfig =
            parse_text(&path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.clone(),
                diagnostics: vec![d],
            })?;
        if !revoke_rule(&mut config.learned_permissions, category, pattern) {
            return Err(WriteError::UnknownRule(category.to_owned()));
        }
        let text = self.render(&path, Some(&current.text), &config)?;
        self.commit(Some(key), &path, &Candidate::Project(config), &text)
    }

    /// Revokes a learned rule of the agent file at `path`.
    pub fn revoke_for_agent(
        &self,
        project: Option<&str>,
        path: &Path,
        category: &str,
        pattern: Option<&str>,
    ) -> Result<Saved, WriteError> {
        self.edit_agent_file(project, path, None, |def| {
            revoke_rule(&mut def.learned_permissions, category, pattern)
        })
        .map_err(|e| match e {
            WriteError::UnknownRule(_) => WriteError::UnknownRule(category.to_owned()),
            other => other,
        })
    }

    fn edit_agent_file(
        &self,
        project: Option<&str>,
        path: &Path,
        expected: Option<&str>,
        edit: impl FnOnce(&mut AgentDef) -> bool,
    ) -> Result<Saved, WriteError> {
        let current = read_text(path)?.ok_or_else(|| WriteError::NotFound(path.to_path_buf()))?;
        if let Some(hash) = expected
            && current.hash != hash
        {
            return Err(WriteError::Conflict {
                path: path.to_path_buf(),
                current: Some(current.hash),
            });
        }
        let mut def: AgentDef =
            parse_text(path, &current.text).map_err(|d| WriteError::Invalid {
                path: path.to_path_buf(),
                diagnostics: vec![d],
            })?;
        if !edit(&mut def) {
            return Err(WriteError::UnknownRule(String::new()));
        }
        let text = self.render(path, Some(&current.text), &def)?;
        self.commit(project, path, &Candidate::Agent(def), &text)
    }
}
