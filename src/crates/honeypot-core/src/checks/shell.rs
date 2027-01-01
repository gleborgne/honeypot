//! A command line cut into the commands it runs, enough to tell whose exit status is seen.
//!
//! This is no shell: what it does not follow (blocks, a group whose output goes elsewhere) gives
//! nothing, and the command is then not recognised. The text of a heredoc is skipped: it is a
//! file being written, never a command.

use std::collections::VecDeque;
use std::iter::Peekable;
use std::str::Chars;

/// How a tool writes its commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
}

/// What stands between two commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    /// `&&`
    And,
    /// `||`
    Or,
    /// `;` or a new line.
    Then,
    /// `|`
    Pipe,
    /// `&`
    Background,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Command {
    pub words: Vec<String>,
    /// What follows it.
    pub link: Option<Link>,
    /// Part of what it prints goes to a file, or nowhere.
    pub redirected: bool,
}

/// The commands of a line, in order; `None` when it holds something not followed here.
pub(super) fn split(line: &str, shell: Shell) -> Option<Vec<Command>> {
    Splitter {
        chars: line.chars().peekable(),
        shell,
        done: Vec::new(),
        command: Command::default(),
        word: None,
        redirecting: false,
        heredocs: VecDeque::new(),
        groups: 0,
    }
    .run()
}

struct Splitter<'a> {
    chars: Peekable<Chars<'a>>,
    shell: Shell,
    done: Vec<Command>,
    command: Command,
    word: Option<String>,
    /// The next word is a file, not an argument.
    redirecting: bool,
    /// The texts that start on the next line.
    heredocs: VecDeque<Heredoc>,
    /// `(` not closed yet.
    groups: u32,
}

/// `<<'EOF'`: its text ends with a line that holds only this word.
struct Heredoc {
    end: String,
    /// `<<-`: tabs may come before the word.
    indented: bool,
}

impl Splitter<'_> {
    fn run(mut self) -> Option<Vec<Command>> {
        let escape = match self.shell {
            Shell::Posix => '\\',
            Shell::PowerShell => '`',
        };
        while let Some(c) = self.chars.next() {
            match c {
                _ if c == escape => match self.chars.next()? {
                    '\n' => {}
                    '\r' => {
                        self.chars.next_if_eq(&'\n');
                    }
                    next => self.push(next),
                },
                // Its commands run one after the other, as without it.
                '(' if self.opens_group() => self.groups += 1,
                ')' if self.groups > 0 => self.close_group()?,
                // A command in the middle of another one.
                '`' | '(' | ')' | '{' | '}' => return None,
                '\'' => self.single_quoted()?,
                '"' => self.double_quoted(escape)?,
                '$' if self.chars.peek() == Some(&'(') => self.substitution()?,
                '$' if self.chars.peek() == Some(&'{') => {
                    self.push('$');
                    self.until('}')?;
                }
                '#' if self.word.is_none() => while self.chars.next_if(|c| *c != '\n').is_some() {},
                '>' => self.redirect_output(),
                '<' => {
                    self.end_word();
                    if self.chars.next_if_eq(&'<').is_some()
                        && self.chars.next_if_eq(&'<').is_none()
                    {
                        self.heredoc()?;
                    } else {
                        self.redirecting = true;
                    }
                }
                '&' => match self.chars.peek() {
                    Some('&') => {
                        self.chars.next();
                        self.end_command(Link::And);
                    }
                    Some('>') => {
                        self.end_word();
                        self.chars.next();
                        self.redirect_output();
                    }
                    // The call operator: `& "C:\Program Files\x.exe"`.
                    _ if self.shell == Shell::PowerShell
                        && self.word.is_none()
                        && self.command.words.is_empty() => {}
                    _ => self.end_command(Link::Background),
                },
                '|' => {
                    let link = match self.chars.next_if_eq(&'|') {
                        Some(_) => Link::Or,
                        None => Link::Pipe,
                    };
                    // `|&` pipes both outputs.
                    if link == Link::Pipe {
                        self.chars.next_if_eq(&'&');
                    }
                    self.end_command(link);
                }
                ';' => self.end_command(Link::Then),
                '\n' => {
                    self.end_command(Link::Then);
                    self.skip_heredocs();
                }
                c if c.is_whitespace() => self.end_word(),
                c => self.push(c),
            }
        }
        self.end_word();
        if self.groups > 0 {
            return None;
        }
        if !self.command.words.is_empty() {
            self.done.push(self.command);
        }
        if let Some(last) = self.done.last_mut()
            && last.link == Some(Link::Then)
        {
            last.link = None;
        }
        Some(self.done)
    }

    /// `(` where a command starts, and not an argument of PowerShell or the `(` of a function.
    fn opens_group(&self) -> bool {
        self.shell == Shell::Posix && self.word.is_none() && self.command.words.is_empty()
    }

    /// What a group prints may go through a pipe or to a file as a whole: its commands, read one
    /// by one, would not say it.
    fn close_group(&mut self) -> Option<()> {
        self.groups -= 1;
        self.end_word();
        while self.chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
        let mut after = self.chars.clone();
        match after.next() {
            None | Some('\n' | '\r' | ';' | ')') => {}
            Some('&') if after.next() != Some('>') => {}
            Some('|') if after.next() == Some('|') => {}
            _ => return None,
        }
        // `(a; b) && c`: the link that follows belongs to the last command.
        if self.command.words.is_empty()
            && let Some(last) = self.done.pop()
        {
            // `(cargo test &)` ends before its command does.
            if last.link == Some(Link::Background) {
                return None;
            }
            self.command = Command { link: None, ..last };
        }
        Some(())
    }

    /// After `<<`: the word that ends the text.
    fn heredoc(&mut self) -> Option<()> {
        if self.shell == Shell::PowerShell {
            return None;
        }
        let indented = self.chars.next_if_eq(&'-').is_some();
        while self.chars.next_if(|c| matches!(c, ' ' | '\t')).is_some() {}
        let mut end = String::new();
        while let Some(c) = self
            .chars
            .next_if(|c| !c.is_whitespace() && !";|&<>()".contains(*c))
        {
            if !matches!(c, '\'' | '"' | '\\') {
                end.push(c);
            }
        }
        self.heredocs.push_back(Heredoc { end, indented });
        Some(())
    }

    /// At the start of a line. A text without its last line goes to the end, as in a shell.
    fn skip_heredocs(&mut self) {
        while let Some(text) = self.heredocs.pop_front() {
            while self.chars.peek().is_some() {
                let mut line = String::new();
                while let Some(c) = self.chars.next_if(|c| *c != '\n') {
                    line.push(c);
                }
                self.chars.next();
                let line = line.trim_end_matches('\r');
                let line = match text.indented {
                    true => line.trim_start_matches('\t'),
                    false => line,
                };
                if line == text.end {
                    break;
                }
            }
        }
    }

    fn push(&mut self, c: char) {
        self.word.get_or_insert_default().push(c);
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        if !std::mem::take(&mut self.redirecting) {
            self.command.words.push(word);
        }
    }

    fn end_command(&mut self, link: Link) {
        self.end_word();
        self.redirecting = false;
        if self.command.words.is_empty() {
            return;
        }
        self.command.link = Some(link);
        self.done.push(std::mem::take(&mut self.command));
    }

    /// After a `>`: `2>&1` shows what goes to the other output, anything else hides it.
    fn redirect_output(&mut self) {
        let numbered = |w: &String| w == "*" || w.chars().all(|c| c.is_ascii_digit());
        if self.word.as_ref().is_some_and(numbered) {
            self.word = None;
        }
        self.end_word();
        self.chars.next_if_eq(&'>');
        if self.chars.next_if_eq(&'&').is_some() {
            while self
                .chars
                .next_if(|c| c.is_ascii_digit() || *c == '-')
                .is_some()
            {}
            return;
        }
        self.command.redirected = true;
        self.redirecting = true;
    }

    fn single_quoted(&mut self) -> Option<()> {
        self.word.get_or_insert_default();
        self.until('\'')
    }

    fn until(&mut self, end: char) -> Option<()> {
        loop {
            match self.chars.next()? {
                c if c == end => return Some(()),
                c => self.push(c),
            }
        }
    }

    fn double_quoted(&mut self, escape: char) -> Option<()> {
        self.word.get_or_insert_default();
        loop {
            match self.chars.next()? {
                '"' => return Some(()),
                c if c == escape => {
                    let next = self.chars.next()?;
                    // `"C:\work"` keeps its backslash.
                    if escape == '\\' && !matches!(next, '"' | '\\' | '$' | '`' | '\n') {
                        self.push(escape);
                    }
                    self.push(next);
                }
                '$' if self.chars.peek() == Some(&'(') => self.substitution()?,
                c => self.push(c),
            }
        }
    }

    /// `$(…)` is a part of its word, whatever it runs.
    fn substitution(&mut self) -> Option<()> {
        self.push('$');
        let mut depth = 0u32;
        loop {
            let c = self.chars.next()?;
            self.push(c);
            match c {
                '(' => depth += 1,
                ')' if depth <= 1 => return Some(()),
                ')' => depth -= 1,
                _ => {}
            }
        }
    }
}
