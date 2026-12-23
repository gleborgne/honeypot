//! Writing Markdown with buttons: what a press on "bold" or "list" changes in the text, how a
//! list goes on at the next line, and which lines show a picture. Offsets are bytes.

use std::ops::Range;

use honeypot_client::description::referenced_files;

/// What a button of the editor does to the selected text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Title, smaller title, still smaller, then plain text again.
    Heading,
    Bold,
    Italic,
    Bullets,
    Numbers,
    /// Boxes to tick.
    Tasks,
    Quote,
    Code,
    Link,
}

/// A change of the text: `text` takes the place of `range`, then `select` is selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub select: Range<usize>,
}

/// What `format` does to `text` where `selection` is. Pressed twice, it undoes itself.
pub fn apply(text: &str, selection: &Range<usize>, format: Format) -> Edit {
    let selection = on_chars(text, selection);
    match format {
        Format::Bold => wrap(text, &selection, "**"),
        Format::Italic => wrap(text, &selection, "*"),
        Format::Code if text[selection.clone()].contains('\n') => fence(text, &selection),
        Format::Code => wrap(text, &selection, "`"),
        Format::Link => link(text, &selection),
        Format::Heading => each_line(text, &selection, heading),
        Format::Quote => {
            let on = every_line(text, &selection, |l| l.starts_with('>'));
            each_line(text, &selection, |line, _| {
                if on {
                    let rest = line.strip_prefix('>').unwrap_or(line);
                    rest.strip_prefix(' ').unwrap_or(rest).to_owned()
                } else {
                    format!("> {line}")
                }
            })
        }
        Format::Bullets => list(text, &selection, Marker::Bullet),
        Format::Numbers => list(text, &selection, Marker::Number(1)),
        Format::Tasks => list(text, &selection, Marker::Task),
    }
}

/// What Enter does at `cursor` in a list or a quote: the next line starts the same way, and an
/// item left empty ends the list. `None`: an ordinary line.
pub fn next_line(text: &str, cursor: usize) -> Option<Edit> {
    let cursor = on_chars(text, &(cursor..cursor)).start;
    let lines = lines_of(text, &(cursor..cursor));
    let line = &text[lines.clone()];
    let (indent, marker, rest) = split(line);
    let (start, next) = match marker {
        Some(marker) => (line.len() - rest.len(), marker.after().text()),
        None if rest.starts_with("> ") => (indent.len() + 2, "> ".to_owned()),
        None => return None,
    };
    if cursor < lines.start + start {
        return None;
    }
    if line[start..].trim().is_empty() {
        return Some(Edit {
            select: lines.start..lines.start,
            range: lines,
            text: String::new(),
        });
    }
    let text = format!("\n{indent}{next}");
    let end = cursor + text.len();
    Some(Edit {
        range: cursor..cursor,
        text,
        select: end..end,
    })
}

/// The smallest change from `old` to `new`; the cursor at `cursor` stays on the same words.
/// `None`: the same text.
pub fn difference(old: &str, new: &str, cursor: usize) -> Option<Edit> {
    if old == new {
        return None;
    }
    let shared = |a: &mut dyn Iterator<Item = (char, char)>| -> usize {
        a.take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum()
    };
    let start = shared(&mut old.chars().zip(new.chars()));
    let tail = shared(&mut old[start..].chars().rev().zip(new[start..].chars().rev()));
    let (old_end, new_end) = (old.len() - tail, new.len() - tail);
    let at = if cursor <= start {
        cursor
    } else if cursor >= old_end {
        cursor - old_end + new_end
    } else {
        new_end
    };
    Some(Edit {
        range: start..old_end,
        text: new[start..new_end].to_owned(),
        select: at..at,
    })
}

/// The files of the task shown in the text: `(line, file)`, the first one of each line.
pub fn pictures(text: &str) -> Vec<(usize, String)> {
    text.split('\n')
        .enumerate()
        .filter(|(_, line)| line.contains("!["))
        .filter_map(|(ix, line)| Some((ix, referenced_files(line).into_iter().next()?)))
        .collect()
}

/// The text as the page shows it: a picture alone on its line stands apart from the words
/// around it, which Markdown would otherwise put beside it. Code is left as it is.
pub fn pictures_apart(text: &str) -> String {
    let mut out = Vec::new();
    let mut code = false;
    let mut after_picture = false;
    for line in text.split('\n') {
        let words = line.trim();
        if words.starts_with("```") || words.starts_with("~~~") {
            code = !code;
        }
        let picture = !code && words.starts_with("![") && words.ends_with(')');
        let follows = out.last().is_some_and(|l: &&str| !l.trim().is_empty());
        if (picture || after_picture) && follows && !words.is_empty() {
            out.push("");
        }
        out.push(line);
        after_picture = picture;
    }
    out.join("\n")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Marker {
    Bullet,
    Number(usize),
    Task,
}

impl Marker {
    fn text(self) -> String {
        match self {
            Self::Bullet => "- ".into(),
            Self::Number(n) => format!("{n}. "),
            Self::Task => "- [ ] ".into(),
        }
    }

    /// The marker of the next item.
    fn after(self) -> Self {
        match self {
            Self::Number(n) => Self::Number(n.saturating_add(1)),
            other => other,
        }
    }

    fn same_kind(self, other: Self) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&other)
    }
}

/// A line in three: its indent, its list marker, its words.
fn split(line: &str) -> (&str, Option<Marker>, &str) {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    for task in ["- [ ] ", "- [x] ", "- [X] ", "* [ ] ", "* [x] "] {
        if let Some(rest) = body.strip_prefix(task) {
            return (indent, Some(Marker::Task), rest);
        }
    }
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = body.strip_prefix(bullet) {
            return (indent, Some(Marker::Bullet), rest);
        }
    }
    if let Some((number, rest)) = body.split_once(". ")
        && number.bytes().all(|b| b.is_ascii_digit())
        && let Ok(number) = number.parse()
    {
        return (indent, Some(Marker::Number(number)), rest);
    }
    (indent, None, body)
}

fn on_chars(text: &str, range: &Range<usize>) -> Range<usize> {
    let floor = |at: usize| {
        let mut at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let start = floor(range.start);
    start..floor(range.end).max(start)
}

/// The whole lines the selection touches, without the last line break. A selection that ends at
/// the start of a line does not take that line.
fn lines_of(text: &str, selection: &Range<usize>) -> Range<usize> {
    let start = text[..selection.start].rfind('\n').map_or(0, |at| at + 1);
    let mut end = selection.end;
    if end > selection.start && text[..end].ends_with('\n') {
        end -= 1;
    }
    let end = text[end..].find('\n').map_or(text.len(), |at| end + at);
    start..end
}

/// Every line with words passes.
fn every_line(text: &str, selection: &Range<usize>, test: impl Fn(&str) -> bool) -> bool {
    let mut lines = text[lines_of(text, selection)]
        .split('\n')
        .filter(|l| !l.trim().is_empty())
        .peekable();
    lines.peek().is_some() && lines.all(test)
}

/// Changes each line; `change` gets the line and how many came before it. Among several lines,
/// the blank ones stay as they are.
fn each_line(
    text: &str,
    selection: &Range<usize>,
    mut change: impl FnMut(&str, usize) -> String,
) -> Edit {
    let range = lines_of(text, selection);
    let old = &text[range.clone()];
    let several = old.contains('\n');
    let mut count = 0;
    let new = old
        .split('\n')
        .map(|line| {
            if several && line.trim().is_empty() {
                return line.to_owned();
            }
            count += 1;
            change(line, count - 1)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let select = if selection.is_empty() {
        // The cursor keeps its place among the words.
        let at = new.len().saturating_sub(range.end - selection.end);
        let at = range.start + on_chars(&new, &(at..at)).start;
        at..at
    } else {
        range.start..range.start + new.len()
    };
    Edit {
        range,
        text: new,
        select,
    }
}

fn heading(line: &str, _: usize) -> String {
    let words = line.trim_start_matches('#');
    let level = line.len() - words.len();
    let words = words.trim_start();
    match level {
        0..=2 => format!("{} {words}", "#".repeat(level + 1)),
        _ => words.to_owned(),
    }
}

fn list(text: &str, selection: &Range<usize>, wanted: Marker) -> Edit {
    let on = every_line(text, selection, |line| {
        split(line).1.is_some_and(|m| m.same_kind(wanted))
    });
    each_line(text, selection, |line, ix| {
        let (indent, _, words) = split(line);
        let marker = match wanted {
            _ if on => String::new(),
            Marker::Number(_) => Marker::Number(ix + 1).text(),
            other => other.text(),
        };
        format!("{indent}{marker}{words}")
    })
}

/// `mark` stands on both sides: one star is italic, two bold, three both.
fn is_wrapped(before: &str, after: &str, mark: &str) -> bool {
    let sign = mark.chars().next().unwrap_or('*');
    let left = before.len() - before.trim_end_matches(sign).len();
    let right = after.len() - after.trim_start_matches(sign).len();
    let both = left.min(right);
    match mark {
        "**" => both >= 2,
        _ => both % 2 == 1,
    }
}

fn wrap(text: &str, selection: &Range<usize>, mark: &str) -> Edit {
    let picked = &text[selection.clone()];
    if picked.contains('\n') {
        return wrap_lines(text, selection, mark);
    }
    // The spaces at the ends stay outside: `** a**` is not bold.
    let words = picked.trim();
    let start = if words.is_empty() {
        selection.start
    } else {
        selection.start + (picked.len() - picked.trim_start().len())
    };
    let end = start + words.len();
    if is_wrapped(&text[..start], &text[end..], mark) {
        let from = start - mark.len();
        return Edit {
            range: from..end + mark.len(),
            text: words.to_owned(),
            select: from..from + words.len(),
        };
    }
    if let Some(bare) = unwrapped(words, mark) {
        return Edit {
            range: start..end,
            text: bare.to_owned(),
            select: start..start + bare.len(),
        };
    }
    let from = start + mark.len();
    Edit {
        range: start..end,
        text: format!("{mark}{words}{mark}"),
        select: from..from + words.len(),
    }
}

/// The words without the marks at their own ends, when they have them.
fn unwrapped<'a>(words: &'a str, mark: &str) -> Option<&'a str> {
    let bare = words.strip_prefix(mark)?.strip_suffix(mark)?;
    let sign = mark.chars().next()?;
    let left = words.len() - words.trim_start_matches(sign).len();
    (!bare.is_empty() && (mark != "*" || left % 2 == 1)).then_some(bare)
}

/// Marks do not reach across lines in Markdown: each line gets its own, after its list marker.
fn wrap_lines(text: &str, selection: &Range<usize>, mark: &str) -> Edit {
    let on = every_line(text, selection, |line| {
        unwrapped(split(line).2.trim(), mark).is_some()
    });
    each_line(text, selection, |line, _| {
        let words = split(line).2;
        let head = &line[..line.len() - words.len()];
        let words = words.trim_end();
        match unwrapped(words, mark) {
            Some(bare) if on => format!("{head}{bare}"),
            Some(_) => line.to_owned(),
            None => format!("{head}{mark}{words}{mark}"),
        }
    })
}

fn fence(text: &str, selection: &Range<usize>) -> Edit {
    let range = lines_of(text, selection);
    let old = &text[range.clone()];
    let bare = old
        .strip_prefix("```\n")
        .and_then(|rest| rest.strip_suffix("\n```"));
    let new = bare.map_or_else(|| format!("```\n{old}\n```"), str::to_owned);
    Edit {
        select: range.start..range.start + new.len(),
        range,
        text: new,
    }
}

fn link(text: &str, selection: &Range<usize>) -> Edit {
    let words = &text[selection.clone()];
    let start = selection.start;
    let (text, select) = if words.starts_with("http://") || words.starts_with("https://") {
        // The address is there: the words are missing.
        (format!("[]({words})"), start + 1..start + 1)
    } else {
        let at = start + words.len() + 3;
        (format!("[{words}](https://)"), at..at + "https://".len())
    };
    Edit {
        range: selection.clone(),
        text,
        select,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses a button on a text whose selection stands between `«` and `»`.
    fn press(marked: &str, format: Format) -> String {
        let start = marked.find('«').unwrap();
        let end = marked.find('»').unwrap() - '«'.len_utf8();
        let text = marked.replace(['«', '»'], "");
        shown(&text, &apply(&text, &(start..end), format))
    }

    fn shown(text: &str, edit: &Edit) -> String {
        let mut out = text.to_owned();
        out.replace_range(edit.range.clone(), &edit.text);
        out.insert(edit.select.end, '»');
        out.insert(edit.select.start, '«');
        out
    }

    fn enter(marked: &str) -> Option<String> {
        let at = marked.find('|').unwrap();
        let text = marked.replace('|', "");
        let edit = next_line(&text, at)?;
        Some(shown(&text, &edit).replace("«»", "|"))
    }

    #[test]
    fn bold_and_italic_come_and_go() {
        assert_eq!(press("un «mot» ici", Format::Bold), "un **«mot»** ici");
        assert_eq!(press("un **«mot»** ici", Format::Bold), "un «mot» ici");
        assert_eq!(press("un «**mot**» ici", Format::Bold), "un «mot» ici");
        assert_eq!(press("un« mot »ici", Format::Bold), "un **«mot»** ici");
        assert_eq!(press("«»", Format::Bold), "**«»**");
        assert_eq!(press("**«»**", Format::Bold), "«»");
        // Italic in bold keeps the bold, both ways.
        assert_eq!(press("**«été»**", Format::Italic), "***«été»***");
        assert_eq!(press("***«été»***", Format::Italic), "**«été»**");
        assert_eq!(press("***«été»***", Format::Bold), "*«été»*");
    }

    #[test]
    fn bold_on_a_list_marks_each_item() {
        assert_eq!(press("«- a\n\n- b»", Format::Bold), "«- **a**\n\n- **b**»");
        assert_eq!(press("«- **a**\n- **b**»", Format::Bold), "«- a\n- b»");
    }

    #[test]
    fn headings_go_down_then_away() {
        assert_eq!(press("Ti«»tre", Format::Heading), "# Ti«»tre");
        assert_eq!(press("# Titre«»", Format::Heading), "## Titre«»");
        assert_eq!(press("### Titre«»", Format::Heading), "Titre«»");
        assert_eq!(press("«»", Format::Heading), "# «»");
    }

    #[test]
    fn lists_replace_each_other() {
        assert_eq!(press("«a\nb»\nc", Format::Bullets), "«- a\n- b»\nc");
        assert_eq!(press("«- a\n- b»", Format::Numbers), "«1. a\n2. b»");
        assert_eq!(press("«1. a\n2. b»", Format::Tasks), "«- [ ] a\n- [ ] b»");
        assert_eq!(press("«- [ ] a\n- [x] b»", Format::Tasks), "«a\nb»");
        // The line after the selected line break stays out.
        assert_eq!(press("«a\n»b", Format::Bullets), "«- a»\nb");
        assert_eq!(press("«»é", Format::Bullets), "- «»é");
    }

    #[test]
    fn quotes_code_and_links() {
        assert_eq!(press("«a\nb»", Format::Quote), "«> a\n> b»");
        assert_eq!(press("«> a\n> b»", Format::Quote), "«a\nb»");
        assert_eq!(press("un «x» ici", Format::Code), "un `«x»` ici");
        assert_eq!(press("«a\nb»", Format::Code), "«```\na\nb\n```»");
        assert_eq!(press("«```\na\nb\n```»", Format::Code), "«a\nb»");
        assert_eq!(press("la «doc»", Format::Link), "la [doc](«https://»)");
        assert_eq!(press("«https://a.fr»", Format::Link), "[«»](https://a.fr)");
    }

    #[test]
    fn a_list_goes_on_at_the_next_line_and_ends_when_empty() {
        assert_eq!(enter("- a|").unwrap(), "- a\n- |");
        assert_eq!(enter("  9. a|b").unwrap(), "  9. a\n  10. |b");
        assert_eq!(enter("- [x] a|\nb").unwrap(), "- [x] a\n- [ ] |\nb");
        assert_eq!(enter("> a|").unwrap(), "> a\n> |");
        assert_eq!(enter("- a\n- |").unwrap(), "- a\n|");
        assert_eq!(enter("|- a"), None);
        assert_eq!(enter("a|"), None);
        assert_eq!(enter("En 2024. Fin|"), None);
    }

    #[test]
    fn a_change_from_outside_leaves_the_cursor_on_its_words() {
        let old = "avant\nlien\naprès";
        let edit = difference(old, "avant\naprès", old.len()).unwrap();
        assert_eq!(shown(old, &edit), "avant\naprès«»");
        let edit = difference(old, "avant\naprès", 2).unwrap();
        assert_eq!(shown(old, &edit), "av«»ant\naprès");
        let edit = difference("un é", "un è", 5).unwrap();
        assert_eq!(shown("un é", &edit), "un è«»");
        assert_eq!(difference(old, old, 0), None);
    }

    #[test]
    fn a_picture_stands_apart_from_the_words() {
        let picture = "![a](attachments/a.png)";
        assert_eq!(
            pictures_apart(&format!("a\n{picture}\nb\nc")),
            format!("a\n\n{picture}\n\nb\nc")
        );
        let apart = format!("{picture}\n\nb");
        assert_eq!(pictures_apart(&apart), apart);
        let code = format!("```\na\n{picture}\nb\n```");
        assert_eq!(pictures_apart(&code), code);
    }

    #[test]
    fn pictures_are_found_by_line() {
        let text = "a\n![capture 1](attachments/capture-1.png)\n[log](attachments/x.log)\n\
                    vu ![b](attachments/b.png)\n![w](https://a.fr/a.png)";
        assert_eq!(
            pictures(text),
            [(1, "capture-1.png".to_owned()), (3, "b.png".to_owned())]
        );
    }
}
