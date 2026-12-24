//! The size of the wake-up message (spec orchestration 7.3): what gives way when it is long.
//!
//! About 2,000 tokens are enough for a routine wake-up. It is a target, not a limit: the news, what the
//! human wrote, what is new and what the agents are doing always stay. What is left out is said.

/// About 2,000 tokens.
pub(super) const TARGET_CHARS: usize = 8_000;
/// What a long description keeps when it gives way.
pub(super) const SHORT_DESCRIPTION: usize = 2_000;
pub(super) const DESCRIPTION: usize = 6_000;
pub(super) const SHORT_SUMMARY: usize = 120;
pub(super) const SUMMARY: usize = 400;

/// One line of the thread.
pub(super) struct Line {
    pub text: String,
    /// New, or written by the human: it stays.
    pub keep: bool,
}

pub(super) fn chars(text: &str) -> usize {
    text.chars().count()
}

/// Takes out the oldest lines that may go, until `over` characters are saved. The first line
/// says how many are missing.
pub(super) fn thread(lines: Vec<Line>, over: usize) -> Vec<String> {
    let mut saved = 0;
    let mut left_out = 0;
    let mut out = Vec::with_capacity(lines.len() + 1);
    for line in lines {
        if saved < over && !line.keep {
            saved += chars(&line.text) + 1;
            left_out += 1;
        } else {
            out.push(line.text);
        }
    }
    if left_out > 0 {
        out.insert(
            0,
            format!("- ({left_out} older entries left out: messages of agents and events)"),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, keep: bool) -> Line {
        Line {
            text: text.to_owned(),
            keep,
        }
    }

    #[test]
    fn the_oldest_entries_of_agents_go_first_and_it_is_said() {
        let lines = || {
            vec![
                line("- agent: old", false),
                line("- human: keep the URLs", true),
                line("- agent: less old", false),
                line("- (new) agent: done", true),
            ]
        };
        let whole = thread(lines(), 0);
        assert_eq!(whole.len(), 4);
        let shorter = thread(lines(), 5);
        assert_eq!(
            shorter[1..],
            [
                "- human: keep the URLs",
                "- agent: less old",
                "- (new) agent: done"
            ]
        );
        assert!(shorter[0].contains("1 older"), "{}", shorter[0]);
        // However long the rest is, the human and the news stay.
        let least = thread(lines(), 10_000);
        assert_eq!(
            least[1..],
            ["- human: keep the URLs", "- (new) agent: done"]
        );
    }
}
