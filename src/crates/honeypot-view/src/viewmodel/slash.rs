//! The "/" menu of a message box: which commands of the harness fit what is being written.

use honeypot_client::SlashCommand;

/// What is written after the `/` while the human is still naming a command. `None`: this is an
/// ordinary message, or the name is over (a space follows it).
pub fn slash_query(text: &str) -> Option<&str> {
    let name = text.strip_prefix('/')?;
    (!name.contains(char::is_whitespace)).then_some(name)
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

/// The message once `command` is chosen, ready for what the human adds.
pub fn slash_text(command: &SlashCommand) -> String {
    format!("/{} ", command.name)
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
        assert_eq!(slash_query("/"), Some(""));
        assert_eq!(slash_query("/rev"), Some("rev"));
        assert_eq!(slash_query("/review "), None);
        assert_eq!(slash_query("/review\nmain"), None);
        assert_eq!(slash_query("see /review"), None);
        assert_eq!(slash_query(""), None);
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
        assert_eq!(slash_text(&command("review", "")), "/review ");
    }

    #[test]
    fn a_long_description_is_cut_to_its_first_sentence() {
        let long = command("x", "Reviews the diff. Use it when…\nSecond line");
        assert_eq!(slash_summary(&long), "Reviews the diff.");
        assert_eq!(slash_summary(&command("x", "Short")), "Short");
        assert_eq!(slash_summary(&command("x", "")), "");
    }
}
