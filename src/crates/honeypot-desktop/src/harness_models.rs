//! The models each harness offers on this machine, for the whole app: the forms read them here.
//!
//! `honeypot_harness::models` asks the CLI itself, **never** an LLM. One result per harness is
//! kept for the life of the app: a form asks for it when it is drawn ([`ensure`]), and opening
//! the list of models asks again when the answer is old or failed ([`refresh`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use gpui_kit::App;
use honeypot_core::HarnessKind;
use honeypot_core::models::{HarnessModels, ModelInfo};
use honeypot_harness::models::ListError;

/// After this time, opening the list asks the harness again.
const FRESH: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    NotInstalled,
    NoAnswer,
}

/// What is known of the models of one harness.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// The last good answer, kept while a new one is read.
    pub list: Option<Arc<HarnessModels>>,
    pub failure: Option<Failure>,
    pub loading: bool,
    asked_at: Option<Instant>,
}

impl Known {
    fn is_due(&self, now: Instant) -> bool {
        let old = |at: Instant| now.duration_since(at) >= FRESH;
        !self.loading && (self.failure.is_some() || self.asked_at.is_none_or(old))
    }
}

#[derive(Default)]
struct State {
    known: BTreeMap<String, Known>,
    /// Mock mode: fixed answers, never a real question.
    fixed: bool,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Whether the harness can be asked. `acp` cannot: its command is in the file of each agent.
pub fn has_list(harness: &str) -> bool {
    harness != "acp"
}

/// What is known now. `harness` is spelled as in the agent file.
pub fn known(harness: &str) -> Known {
    state().known.get(harness).cloned().unwrap_or_default()
}

/// The last list of a harness, if it ever answered.
pub fn list(harness: &str) -> Option<Arc<HarnessModels>> {
    known(harness).list
}

/// Asks the harness, the first time only. The windows are drawn again with the answer.
pub fn ensure(harness: &str, cx: &mut App) {
    if known(harness).asked_at.is_none() {
        ask(harness, cx);
    }
}

/// Asks again when the last answer failed or is old.
pub fn refresh(harness: &str, cx: &mut App) {
    if known(harness).is_due(Instant::now()) {
        ask(harness, cx);
    }
}

fn ask(harness: &str, cx: &mut App) {
    let Some(kind) = kind(harness) else {
        return;
    };
    {
        let mut st = state();
        if st.fixed {
            return;
        }
        let known = st.known.entry(harness.to_owned()).or_default();
        if known.loading {
            return;
        }
        known.loading = true;
        known.asked_at = Some(Instant::now());
    }
    let harness = harness.to_owned();
    let work = cx.background_executor().spawn(async move {
        let answer = read(kind);
        let mut st = state();
        let known = st.known.entry(harness).or_default();
        known.loading = false;
        match answer {
            Ok(list) => {
                known.list = Some(Arc::new(list));
                known.failure = None;
            }
            Err(failure) => known.failure = Some(failure),
        }
    });
    cx.spawn(async move |cx| {
        work.await;
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

pub fn kind(harness: &str) -> Option<HarnessKind> {
    serde_json::from_value(harness.into()).ok()
}

/// Asks on a small runtime of its own. Blocks a second or two, never more than the limit of
/// `honeypot_harness::models`.
fn read(kind: HarnessKind) -> Result<HarnessModels, Failure> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Failure::NoAnswer)?;
    runtime
        .block_on(honeypot_harness::models::list(kind))
        .map_err(|e| {
            eprintln!("honeypot-desktop: models of {kind}: {e}");
            match e {
                ListError::NotInstalled(_) => Failure::NotInstalled,
                _ => Failure::NoAnswer,
            }
        })
}

/// Mock mode (`--mock`): sample lists for three harnesses; the others are not installed.
pub fn set_mock() {
    let model = |id: &str, name: &str, efforts: &[&str]| ModelInfo {
        id: id.into(),
        name: name.into(),
        full_id: None,
        efforts: Some(efforts.iter().map(|e| (*e).to_owned()).collect()),
    };
    let four = ["low", "medium", "high", "xhigh"];
    let five = ["low", "medium", "high", "xhigh", "max"];
    let lists = [
        (
            "claude",
            vec![
                model("opus", "Opus", &five),
                model("sonnet", "Sonnet", &five),
                model("haiku", "Haiku", &[]),
            ],
        ),
        (
            "codex",
            vec![
                model("gpt-5-codex", "GPT-5 Codex", &four),
                model("gpt-5", "GPT-5", &["minimal", "low", "medium", "high"]),
            ],
        ),
        (
            "antigravity",
            vec![
                model("gemini-pro", "Gemini Pro", &four),
                model("gemini-flash", "Gemini Flash", &["low", "medium", "high"]),
                model("team", "Team", &[]),
            ],
        ),
    ];
    let mut st = state();
    st.fixed = true;
    for (harness, models) in lists {
        let list = HarnessModels {
            default: models.first().cloned(),
            models,
        };
        st.known.insert(
            harness.to_owned(),
            Known {
                list: Some(Arc::new(list)),
                asked_at: Some(Instant::now()),
                ..Known::default()
            },
        );
    }
    for harness in ["opencode", "pi"] {
        st.known.insert(
            harness.to_owned(),
            Known {
                failure: Some(Failure::NotInstalled),
                asked_at: Some(Instant::now()),
                ..Known::default()
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_is_read_again_when_it_failed_or_is_old() {
        let now = Instant::now();
        let good = Known {
            asked_at: Some(now),
            ..Known::default()
        };
        assert!(Known::default().is_due(now));
        assert!(!good.is_due(now));
        assert!(good.is_due(now + FRESH));
        let failed = Known {
            failure: Some(Failure::NoAnswer),
            ..good.clone()
        };
        assert!(failed.is_due(now));
        let running = Known {
            loading: true,
            ..failed
        };
        assert!(!running.is_due(now + FRESH));
    }

    #[test]
    fn harnesses_are_spelled_as_in_the_agent_file() {
        for harness in honeypot_view::catalog_draft::HARNESSES {
            assert_eq!(kind(&harness.to_string()), Some(harness));
        }
        assert_eq!(kind("unknown"), None);
    }
}
