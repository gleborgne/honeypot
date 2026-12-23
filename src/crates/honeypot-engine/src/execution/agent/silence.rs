//! An agent that works for long without a word on its progress: when to ask it.

use crate::tools::engine_tool_name;

/// Actions without news after which the agent is asked where it is.
const MAX_SILENT_ACTIONS: usize = 20;

/// What it is told, during its turn.
pub(super) const ASK_PROGRESS: &str = "HoneyPot (automatic message, not the human): the human has \
had no news of your progress for a while. Bring your to-do list up to date if you keep one, else \
call `report_progress` with your current step and their number. Then go on with your work: do not \
answer this message.";

/// Counts the actions of an agent since its last news.
#[derive(Debug, Default)]
pub(super) struct Silence(usize);

impl Silence {
    /// The agent said where it is, or was just asked for something.
    pub fn broken(&mut self) {
        self.0 = 0;
    }

    /// The agent called `tool`. `true`: it is time to ask it, and the count starts again.
    /// The tools of HoneyPot are no work, so they do not count.
    pub fn action(&mut self, tool: &str) -> bool {
        match engine_tool_name(tool) {
            Some("report_progress") => self.broken(),
            Some(_) => {}
            None => self.0 += 1,
        }
        let ask = self.0 >= MAX_SILENT_ACTIONS;
        if ask {
            self.broken();
        }
        ask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many times the agent is asked during `count` calls of `tool`.
    fn asked(silence: &mut Silence, tool: &str, count: usize) -> usize {
        (0..count).filter(|_| silence.action(tool)).count()
    }

    #[test]
    fn a_silent_agent_is_asked_once_per_stretch() {
        let mut silence = Silence::default();
        assert_eq!(asked(&mut silence, "Read", MAX_SILENT_ACTIONS - 1), 0);
        assert_eq!(asked(&mut silence, "Read", 1), 1);
        assert_eq!(asked(&mut silence, "Read", MAX_SILENT_ACTIONS - 1), 0);
    }

    #[test]
    fn a_report_starts_the_count_again() {
        let mut silence = Silence::default();
        asked(&mut silence, "Bash", MAX_SILENT_ACTIONS - 1);
        assert!(!silence.action("mcp__honeypot__report_progress"));
        assert_eq!(asked(&mut silence, "Bash", MAX_SILENT_ACTIONS - 1), 0);
    }

    #[test]
    fn the_tools_of_honeypot_do_not_count() {
        let mut silence = Silence::default();
        let calls = MAX_SILENT_ACTIONS * 2;
        assert_eq!(
            asked(&mut silence, "mcp__honeypot__publish_document", calls),
            0
        );
    }
}
