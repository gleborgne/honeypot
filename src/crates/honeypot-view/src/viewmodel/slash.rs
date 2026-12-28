//! The "/" menu of a message box: which commands of the harness fit what is being written.

use honeypot_client::SlashCommand;

/// A command being named at the caret, at the start of a message or after other words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashTyped<'a> {
    /// The message before the `/`.
    pub before: &'a str,
    /// What is written of the name.
    pub query: &'a str,
    /// The message after the caret.
    pub after: &'a str,
}

impl SlashTyped<'_> {
    /// The message is this command and nothing else: only then can HoneyPot do it itself.
    pub fn is_alone(&self) -> bool {
        self.before.trim().is_empty() && self.after.trim().is_empty()
    }

    /// The message once `command` is chosen, and where the caret goes, in bytes: ready for what
    /// the human adds.
    pub fn with(&self, command: &SlashCommand) -> (String, usize) {
        let start = format!("{}/{} ", self.before, command.name);
        let caret = start.len();
        // The space after the name may be there already.
        let after = self.after.strip_prefix(' ').unwrap_or(self.after);
        (start + after, caret)
    }
}

/// `caret`: in bytes. `None`: these are ordinary words, or the name is over (a space follows it).
pub fn slash_typed(text: &str, caret: usize) -> Option<SlashTyped<'_>> {
    let (written, after) = text.split_at_checked(caret)?;
    let word = written.rfind(char::is_whitespace).map_or(0, |at| {
        at + written[at..].chars().next().map_or(1, char::len_utf8)
    });
    let query = written[word..].strip_prefix('/')?;
    // In the middle of a word, nothing is being named.
    let ends = after.chars().next().is_none_or(char::is_whitespace);
    ends.then_some(SlashTyped {
        before: &written[..word],
        query,
        after,
    })
}

/// The commands that fit, best first: the very name, a name that starts so, a name that contains
/// it, then a description with a word that starts so. The order of the harness is kept inside each
/// group.
pub fn slash_matches<'a>(commands: &'a [SlashCommand], query: &str) -> Vec<&'a SlashCommand> {
    let query = query.to_lowercase();
    let mut found: Vec<(u8, &SlashCommand)> = commands
        .iter()
        .filter_map(|command| {
            let name = command.name.to_lowercase();
            let rank = if name == query {
                0
            } else if name.starts_with(&query) {
                1
            } else if name.contains(&query) {
                2
            } else if has_word(&command.description, &query) {
                3
            } else {
                return None;
            };
            Some((rank, command))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, command)| command).collect()
}

fn has_word(text: &str, start: &str) -> bool {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(start))
}

/// The row reached from `selected` with an arrow key; the list goes round.
pub fn slash_step(selected: usize, count: usize, down: bool) -> usize {
    match count {
        0 => 0,
        _ if down => (selected + 1) % count,
        _ => (selected.min(count) + count - 1) % count,
    }
}

/// The first sentence of a description, on one line: some harnesses give a whole page.
pub fn slash_summary(command: &SlashCommand) -> &str {
    let line = command.description.trim().lines().next().unwrap_or("");
    match line.find(". ") {
        Some(end) => &line[..=end],
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(name: &str, description: &str) -> SlashCommand {
        SlashCommand {
            name: name.into(),
            description: description.into(),
            hint: None,
        }
    }

    fn names<'a>(commands: &'a [SlashCommand], query: &str) -> Vec<&'a str> {
        slash_matches(commands, query)
            .into_iter()
            .map(|c| c.name.as_str())
            .collect()
    }

    #[test]
    fn only_the_name_of_a_command_opens_the_menu() {
        let query = |text: &'static str| slash_typed(text, text.len()).map(|typed| typed.query);
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("/rev"), Some("rev"));
        assert_eq!(query("/review "), None);
        assert_eq!(query("/review\nmain"), None);
        assert_eq!(query(""), None);
        // After other words too, but not inside one.
        assert_eq!(query("Fixé, puis /"), Some(""));
        assert_eq!(query("fix it\u{a0}/rev"), Some("rev"));
        assert_eq!(query("fix it\n/rev"), Some("rev"));
        assert_eq!(query("src/rev"), None);
        assert_eq!(query("https://"), None);
    }

    #[test]
    fn the_command_is_the_one_at_the_caret() {
        let text = "use /rev on main";
        let typed = slash_typed(text, 8).unwrap();
        assert_eq!(
            (typed.before, typed.query, typed.after),
            ("use ", "rev", " on main")
        );
        assert!(!typed.is_alone());
        assert_eq!(slash_typed(text, 6), None);
        assert_eq!(slash_typed(text, text.len()), None);
        assert_eq!(slash_typed("é", 1), None);
        assert!(slash_typed("/mod", 4).unwrap().is_alone());
        assert!(!slash_typed("/ fix it", 1).unwrap().is_alone());
    }

    #[test]
    fn the_closest_names_come_first() {
        let commands = [
            command("notes", "Writes a review of the week"),
            command("code-review", ""),
            command("review-all", ""),
            command("Review", ""),
            command("compact", "Shortens the conversation"),
        ];
        assert_eq!(
            names(&commands, "review"),
            ["Review", "review-all", "code-review", "notes"]
        );
        assert_eq!(names(&commands, "conv"), ["compact"]);
        // Inside a word, a few letters mean nothing.
        assert!(names(&commands, "sation").is_empty());
        assert_eq!(names(&commands, "").len(), 5);
        assert!(names(&commands, "zzz").is_empty());
    }

    #[test]
    fn the_arrows_go_round() {
        assert_eq!(slash_step(0, 3, true), 1);
        assert_eq!(slash_step(2, 3, true), 0);
        assert_eq!(slash_step(0, 3, false), 2);
        assert_eq!(slash_step(0, 0, true), 0);
        assert_eq!(slash_step(9, 3, false), 2);
    }

    #[test]
    fn a_chosen_command_waits_for_its_argument() {
        let chosen = |text: &str, caret| {
            let (text, caret) = slash_typed(text, caret)
                .unwrap()
                .with(&command("review", ""));
            let after = text[caret..].to_owned();
            (text, after)
        };
        assert_eq!(chosen("/re", 3), ("/review ".into(), String::new()));
        assert_eq!(chosen("fix, then /", 11).0, "fix, then /review ");
        let inside = chosen("use /rev on main", 8);
        assert_eq!(inside, ("use /review on main".into(), "on main".into()));
    }

    #[test]
    fn a_long_description_is_cut_to_its_first_sentence() {
        let long = command("x", "Reviews the diff. Use it when…\nSecond line");
        assert_eq!(slash_summary(&long), "Reviews the diff.");
        assert_eq!(slash_summary(&command("x", "Short")), "Short");
        assert_eq!(slash_summary(&command("x", "")), "");
    }
}
