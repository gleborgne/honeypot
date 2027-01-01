//! A task that opens: its page is drawn once, whole. Nobody waits for long: what comes late takes
//! its place after.

use std::time::Duration;

use gpui_kit::Div;
use honeypot_ui::components::muted;
use honeypot_ui::i18n::tr;
use honeypot_view::tabs::Tab;

use crate::app::Shell;

/// How long the conversation waits for the documents and the report. It is also how long nothing
/// says that the page loads: an answer that comes at once makes nothing blink.
pub(crate) const PATIENCE: Duration = Duration::from_millis(150);

/// Whether the page can be drawn now. Says whether that is new.
pub(crate) fn settle(shell: &mut Shell) -> bool {
    let st = &shell.thread;
    let (talk, documents) = st.heard;
    if st.ready || !talk {
        return false;
    }
    let report = super::summary_document(&st.documents).is_none()
        || st.page(&Tab::Home).document.is_some()
        || !st.tabs().visible().any(|tab| *tab == Tab::Home);
    shell.thread.ready = whole(documents && report, st.entered.elapsed());
    shell.thread.ready
}

/// The conversation is here: whether it is drawn without waiting any more for the rest.
fn whole(rest: bool, waited: Duration) -> bool {
    rest || waited >= PATIENCE
}

/// The task that is open has something to draw that time alone brings.
pub(crate) fn follow(shell: &mut Shell) -> bool {
    shell.thread.task.is_some() && !shell.thread.ready && {
        settle(shell);
        true
    }
}

/// Where the page waits; nothing at first.
pub(super) fn loading(shell: &Shell) -> Option<Div> {
    (shell.thread.entered.elapsed() >= PATIENCE).then(|| muted(tr("ui.project.loading")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_waits_for_its_report_but_not_for_long() {
        let soon = Duration::from_millis(20);
        assert!(!whole(false, soon), "the report would push the page after");
        assert!(whole(true, soon), "nothing to wait for");
        assert!(whole(false, PATIENCE), "a slow report holds nothing back");
    }
}
