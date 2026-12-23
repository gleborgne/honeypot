//! Reading a command a person typed in one line (`command:` of an agent).

/// The program and its arguments. Quotes (`"` or `'`) hold a word with spaces together; a `\`
/// is an ordinary character, so a Windows path is written as it is. `None`: nothing to run,
/// or a quote that is never closed.
pub fn split_command(line: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    let runs = quote.is_none() && words.first().is_some_and(|program| !program.is_empty());
    runs.then_some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_split_into_words() {
        let split = |line| split_command(line).unwrap();
        assert_eq!(split("  goose   acp "), ["goose", "acp"]);
        assert_eq!(
            split(r#""C:\Program Files\x\agent.exe" --name 'my agent' """#),
            [r"C:\Program Files\x\agent.exe", "--name", "my agent", ""]
        );
        assert_eq!(split(r"C:\bin\a.exe"), [r"C:\bin\a.exe"]);
    }

    #[test]
    fn a_line_that_runs_nothing_is_refused() {
        for line in ["", "  ", r#""goose acp"#, r#""" acp"#] {
            assert_eq!(split_command(line), None, "{line}");
        }
    }
}
