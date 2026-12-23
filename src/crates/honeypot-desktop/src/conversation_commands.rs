//! The commands each conversation offers, kept for the whole app.
//!
//! The service starts the harness to read them (never an LLM), which takes a second or two: they
//! are asked when the human writes a `/`, and kept for a while.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{App, Global};
use honeypot_client::{ConversationRef, ServiceClient, SlashCommand};

/// After this time, a new `/` asks the harness again.
const FRESH: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Default)]
pub struct Known {
    /// The last good answer, kept while a new one is read.
    pub list: Option<Arc<Vec<SlashCommand>>>,
    pub failed: bool,
    loading: bool,
    asked_at: Option<Instant>,
}

impl Known {
    fn is_due(&self, now: Instant) -> bool {
        let old = |at: Instant| now.duration_since(at) >= FRESH;
        !self.loading && (self.failed || self.asked_at.is_none_or(old))
    }
}

#[derive(Default)]
struct Commands(HashMap<ConversationRef, Known>);

impl Global for Commands {}

pub fn known(conversation: &ConversationRef, cx: &App) -> Known {
    cx.try_global::<Commands>()
        .and_then(|commands| commands.0.get(conversation).cloned())
        .unwrap_or_default()
}

/// Asks for the commands when they are not known, are old, or could not be read. A failure stays
/// in the menu: it must not take the error banner, since the message can be sent anyway.
pub fn refresh(conversation: &ConversationRef, client: Arc<dyn ServiceClient>, cx: &mut App) {
    let now = Instant::now();
    let commands = &mut cx.default_global::<Commands>().0;
    let known = commands.entry(conversation.clone()).or_default();
    if !known.is_due(now) {
        return;
    }
    known.loading = true;
    known.failed = false;
    known.asked_at = Some(now);
    let conversation = conversation.clone();
    let asked = conversation.clone();
    let work = cx
        .background_executor()
        .spawn(async move { client.commands(&asked) });
    cx.spawn(async move |cx| {
        let answer = work.await;
        cx.update(|cx| {
            let commands = &mut cx.default_global::<Commands>().0;
            let known = commands.entry(conversation).or_default();
            known.loading = false;
            match answer {
                Ok(list) => known.list = Some(Arc::new(list)),
                Err(e) => {
                    eprintln!("honeypot-desktop: commands of the agent: {e}");
                    known.failed = true;
                }
            }
            cx.refresh_windows();
        });
    })
    .detach();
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
            failed: true,
            ..good.clone()
        };
        assert!(failed.is_due(now));
        let running = Known {
            loading: true,
            ..failed
        };
        assert!(!running.is_due(now + FRESH));
    }
}
