//! Git configuration passed to the processes the engine starts in a workspace
//! (agents, shell actions, `run_check`), through git's `GIT_CONFIG_COUNT` /
//! `GIT_CONFIG_KEY_<n>` / `GIT_CONFIG_VALUE_<n>` environment variables.
//!
//! On Windows, worktrees live deep in the data folder; without `core.longpaths` the
//! git of an agent fails on the repository's long paths. HoneyPot's own git calls pass
//! `-c core.longpaths=true` (`honeypot-git`); this module does the same for git
//! commands run by the agents themselves.

use std::collections::BTreeMap;

const COUNT: &str = "GIT_CONFIG_COUNT";

/// Settings added on Windows.
const WINDOWS_SETTINGS: &[(&str, &str)] = &[("core.longpaths", "true")];

/// Variables to set so git also sees `settings`, appended after the entries already
/// declared by `env` (variables the engine sets) or, failing that, by `inherited`
/// (the `GIT_CONFIG_COUNT` of HoneyPot's own environment, which the child inherits
/// along with its `GIT_CONFIG_KEY_<n>`/`VALUE_<n>`). An unreadable count counts as 0.
pub fn git_config_vars(
    env: &BTreeMap<String, String>,
    inherited: Option<&str>,
    settings: &[(&str, &str)],
) -> Vec<(String, String)> {
    if settings.is_empty() {
        return Vec::new();
    }
    let start: usize = env
        .get(COUNT)
        .map(String::as_str)
        .or(inherited)
        .and_then(|c| c.trim().parse().ok())
        .unwrap_or(0);
    let mut out = Vec::new();
    for (i, (key, value)) in settings.iter().enumerate() {
        out.push((format!("GIT_CONFIG_KEY_{}", start + i), (*key).to_owned()));
        out.push((
            format!("GIT_CONFIG_VALUE_{}", start + i),
            (*value).to_owned(),
        ));
    }
    out.push((COUNT.to_owned(), (start + settings.len()).to_string()));
    out
}

/// Adds the platform's git settings (`core.longpaths=true` on Windows) to `env`.
pub(crate) fn add_platform_git_config(env: &mut BTreeMap<String, String>) {
    if !cfg!(windows) {
        return;
    }
    let inherited = std::env::var(COUNT).ok();
    let vars = git_config_vars(env, inherited.as_deref(), WINDOWS_SETTINGS);
    env.extend(vars);
}

/// The platform's git settings as a fresh variable list (for `Command::envs`).
pub(crate) fn platform_git_config() -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    add_platform_git_config(&mut env);
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &[(&str, &str)] = &[("core.longpaths", "true")];

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn starts_at_zero_without_existing_entries() {
        let vars = git_config_vars(&BTreeMap::new(), None, LONG);
        assert_eq!(
            map(&vars
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect::<Vec<_>>()),
            map(&[
                ("GIT_CONFIG_COUNT", "1"),
                ("GIT_CONFIG_KEY_0", "core.longpaths"),
                ("GIT_CONFIG_VALUE_0", "true"),
            ])
        );
    }

    #[test]
    fn appends_after_inherited_entries() {
        let vars: BTreeMap<_, _> = git_config_vars(&BTreeMap::new(), Some("2"), LONG)
            .into_iter()
            .collect();
        assert_eq!(vars["GIT_CONFIG_COUNT"], "3");
        assert_eq!(vars["GIT_CONFIG_KEY_2"], "core.longpaths");
        assert!(!vars.contains_key("GIT_CONFIG_KEY_0"));
    }

    #[test]
    fn engine_entries_win_over_inherited_count() {
        let env = map(&[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "user.name"),
            ("GIT_CONFIG_VALUE_0", "bot"),
        ]);
        let vars: BTreeMap<_, _> = git_config_vars(&env, Some("5"), LONG).into_iter().collect();
        assert_eq!(vars["GIT_CONFIG_COUNT"], "2");
        assert_eq!(vars["GIT_CONFIG_KEY_1"], "core.longpaths");
    }

    #[test]
    fn unreadable_count_counts_as_zero() {
        let vars: BTreeMap<_, _> = git_config_vars(&BTreeMap::new(), Some("x"), LONG)
            .into_iter()
            .collect();
        assert_eq!(vars["GIT_CONFIG_COUNT"], "1");
        assert!(git_config_vars(&BTreeMap::new(), None, &[]).is_empty());
    }

    #[test]
    fn platform_config_on_windows_only() {
        let env = platform_git_config();
        if cfg!(windows) {
            // The index depends on the test runner's own environment.
            let last = env["GIT_CONFIG_COUNT"].parse::<usize>().unwrap() - 1;
            assert_eq!(env[&format!("GIT_CONFIG_KEY_{last}")], "core.longpaths");
            assert_eq!(env[&format!("GIT_CONFIG_VALUE_{last}")], "true");
        } else {
            assert!(env.is_empty());
        }
    }
}
