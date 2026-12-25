//! A command line cut into the commands it runs, enough to tell whose exit status is seen.
//!
//! This is no shell: what it does not follow (groups, blocks, heredocs) gives nothing, and the
//! command is then not recognised.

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
                        return None;
                    }
                    self.redirecting = true;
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
                ';' | '\n' => self.end_command(Link::Then),
                c if c.is_whitespace() => self.end_word(),
                c => self.push(c),
            }
        }
        self.end_word();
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
