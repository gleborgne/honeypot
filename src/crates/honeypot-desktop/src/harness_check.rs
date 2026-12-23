//! Which harnesses (Claude Code, Codex…) are installed on this machine, for the whole app.
//!
//! The check itself is `honeypot_harness::doctor` (the same one the service runs for
//! `GET /harnesses?check=true`): a `PATH` lookup and `<cli> --version`, **never** an LLM call,
//! so it costs no quota. It runs here, in the app, because the first-launch screen needs it
//! before the service exists.
//!
//! One process-wide result: the app starts a check at launch ([`start`]); the onboarding asks
//! again ([`recheck`]); any screen can read it without owning state:
//!
//! - [`is_missing`]: is this harness known to be absent? (`false` while unknown);
//! - [`missing_notice`]: one calm sentence for the harnesses a screen uses (an agent, a list of
//!   agents, the header), or `None` when they are all there or the check is not done.
//!
//! No UI here.

use std::sync::{Mutex, MutexGuard, OnceLock};

use gpui_kit::SharedString;
use honeypot_core::HarnessKind;

use honeypot_client::HarnessHealth;
use honeypot_ui::i18n::{tr, trf};

/// The harnesses HoneyPot knows the command of, in display order.
pub const KNOWN: [&str; 5] = ["claude", "codex", "antigravity", "opencode", "pi"];

#[derive(Default)]
struct State {
    health: Option<Vec<HarnessHealth>>,
    checking: bool,
    /// Mock mode: a fixed answer, never a real check.
    fixed: bool,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Mock mode (`--mock`): the answer the screens get. `None` shows a check in progress.
pub fn set_fixed(health: Option<Vec<HarnessHealth>>) {
    let mut st = state();
    st.checking = health.is_none();
    st.health = health;
    st.fixed = true;
}

/// Starts the check in the background, once at launch. Returns at once.
pub fn start() {
    recheck();
}

/// Checks again (the "Check again" button, after an install). Ignored while a check runs.
pub fn recheck() {
    {
        let mut st = state();
        if st.fixed || st.checking {
            return;
        }
        st.checking = true;
    }
    let spawned = std::thread::Builder::new()
        .name("honeypot-harness-check".into())
        .spawn(|| {
            let health = detect();
            let mut st = state();
            st.health = Some(health);
            st.checking = false;
        });
    if spawned.is_err() {
        state().checking = false;
    }
}

/// Runs the doctor of `honeypot-harness` on a small runtime of its own. Blocks a few seconds at
/// most (`--version` has a timeout).
pub fn detect() -> Vec<HarnessHealth> {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Vec::new();
    };
    runtime
        .block_on(honeypot_harness::doctor::check_all())
        .into_iter()
        .map(|h| HarnessHealth {
            harness: h.harness.to_string(),
            program: h.program,
            installed: h.installed,
            path: h.path,
            version: h.version,
            logged_in: h.logged_in,
        })
        .collect()
}

/// The last result; `None` until the first check ends.
pub fn health() -> Option<Vec<HarnessHealth>> {
    state().health.clone()
}

/// A check is running.
pub fn checking() -> bool {
    state().checking
}

/// `true` when `harness` (`claude`, `codex`…) is known to be absent. Unknown → `false`: the app
/// never warns on a guess.
pub fn is_missing(harness: &str) -> bool {
    state()
        .health
        .as_deref()
        .is_some_and(|h| !missing_among(h, &[harness]).is_empty())
}

/// One calm sentence naming the harnesses of `used` that are not installed, or `None`. A
/// harness named twice is said once. For a header, an agent page or a list of agents.
pub fn missing_notice(used: &[&str]) -> Option<SharedString> {
    let health = state().health.clone()?;
    notice(&missing_among(&health, used))
}

/// The harnesses of `used` that the check found absent, once each, in the order of `used`.
/// Names are matched without case; a harness the check does not know is never "missing".
pub fn missing_among(health: &[HarnessHealth], used: &[&str]) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    for name in used {
        let name = normalize(name);
        let absent = health
            .iter()
            .any(|h| h.harness.eq_ignore_ascii_case(&name) && !h.installed);
        if absent && !missing.contains(&name) {
            missing.push(name);
        }
    }
    missing
}

/// The sentence for a list of missing harnesses (from [`missing_among`]).
pub fn notice(missing: &[String]) -> Option<SharedString> {
    let names: Vec<&str> = missing.iter().map(|m| label(m)).collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(trf(
            "ui.harness.missing_one",
            &[("name", (*one).to_owned())],
        )),
        many => Some(trf(
            "ui.harness.missing_many",
            &[("names", many.join(&format!(" {} ", tr("ui.harness.and"))))],
        )),
    }
}

/// `claude-code` and other spellings of the YAML, and the product name shown on screen
/// (`HarnessKind` names win).
pub fn normalize(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    match name.as_str() {
        "claude-code" | "claude_code" | "claude code" | "claudecode" => {
            HarnessKind::Claude.to_string()
        }
        _ => name,
    }
}

/// The product name of a harness (not translated).
pub fn label(harness: &str) -> &str {
    match harness {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        "opencode" => "OpenCode",
        "pi" => "Pi",
        other => other,
    }
}

/// The command that installs a harness, shown under a missing one. `None` when unknown.
pub fn install_command(harness: &str) -> Option<&'static str> {
    match harness {
        "claude" => Some("npm install -g @anthropic-ai/claude-code"),
        "codex" => Some("npm install -g @openai/codex"),
        // No npm package: Google's own installer.
        "antigravity" if cfg!(windows) => {
            Some("irm https://antigravity.google/cli/install.ps1 | iex")
        }
        "antigravity" => Some("curl -fsSL https://antigravity.google/cli/install.sh | bash"),
        "opencode" => Some("npm install -g opencode-ai"),
        "pi" if cfg!(windows) => Some("irm https://pi.dev/install.ps1 | iex"),
        "pi" => Some("curl -fsSL https://pi.dev/install.sh | sh"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn health(harness: &str, installed: bool) -> HarnessHealth {
        HarnessHealth {
            harness: harness.into(),
            program: harness.into(),
            installed,
            path: None,
            version: None,
            logged_in: None,
        }
    }

    #[test]
    fn only_harnesses_known_to_be_absent_are_missing() {
        let all = [health("claude", true), health("codex", false)];
        assert!(missing_among(&all, &["claude"]).is_empty());
        assert_eq!(
            missing_among(&all, &["codex", "Codex", "claude"]),
            ["codex"]
        );
        // A harness the check does not cover (fake, acp) is never reported.
        assert!(missing_among(&all, &["fake", "acp"]).is_empty());
        assert_eq!(
            missing_among(&[health("claude", false)], &["claude-code"]),
            ["claude"]
        );
    }

    #[test]
    fn the_product_name_is_understood_too() {
        for harness in KNOWN {
            assert_eq!(normalize(label(harness)), harness);
        }
    }

    #[test]
    fn the_notice_names_each_missing_harness_once() {
        // The current locale (other tests may switch it): the words come from the catalog.
        assert_eq!(notice(&[]), None);
        let one = notice(&["codex".into()]).unwrap();
        assert!(one.contains("Codex"), "{one}");
        let two = notice(&["claude".into(), "codex".into()]).unwrap();
        assert!(
            two.contains("Claude Code") && two.contains("Codex"),
            "{two}"
        );
        assert!(!two.contains("ui.harness"), "{two}");
    }

    #[test]
    fn every_known_harness_has_a_name_and_an_install_command() {
        for harness in KNOWN {
            assert_ne!(label(harness), harness);
            assert!(install_command(harness).is_some());
        }
    }

    /// The real check on this machine: it must answer (installed or not) without an LLM.
    #[test]
    fn the_real_check_answers_for_each_known_harness() {
        let found = detect();
        let names: Vec<&str> = found.iter().map(|h| h.harness.as_str()).collect();
        assert_eq!(names, KNOWN);
        for h in found {
            assert_eq!(h.installed, h.path.is_some());
        }
    }
}
