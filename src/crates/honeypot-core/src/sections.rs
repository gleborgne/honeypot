//! Markdown sections shared by readers and document previews.

/// The code fence a line starts with: its character, its length and what follows it.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim();
    let mark = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let rest = line.trim_start_matches(mark);
    let length = line.len() - rest.len();
    (length >= 3).then(|| (mark, length, rest.trim()))
}

/// Headings outside code blocks: (byte offset, level, title). A block that nobody closes hides
/// nothing: neither the end of the text nor the next block that opens.
pub fn headings(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    // The open block, and the headings that are lines of code once it closes.
    let mut open: Option<(char, usize)> = None;
    let mut inside = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if let Some((mark, length, info)) = fence(line) {
            match open {
                None => open = Some((mark, length)),
                Some((m, l)) if m == mark && length >= l => {
                    if info.is_empty() {
                        open = None;
                        inside.clear();
                    } else {
                        // Only an opening says a language: the one before never closed.
                        open = Some((mark, length));
                        out.append(&mut inside);
                    }
                }
                Some(_) => {}
            }
        } else {
            let level = line.bytes().take_while(|b| *b == b'#').count();
            if (1..=6).contains(&level) && line[level..].starts_with([' ', '\t']) {
                let title = line[level..].trim().trim_end_matches('#').trim_end();
                let found = (offset, level, title);
                if open.is_some() {
                    inside.push(found);
                } else {
                    out.push(found);
                }
            }
        }
        offset += line.len();
    }
    out.append(&mut inside);
    out
}

/// The section whose title matches, with its sub-sections.
fn section(text: &str, matches: impl Fn(&str) -> bool) -> Option<&str> {
    let all = headings(text);
    let ix = all.iter().position(|(_, _, title)| matches(title))?;
    let (start, level, _) = all[ix];
    let end = all[ix + 1..]
        .iter()
        .find(|(_, l, _)| *l <= level)
        .map_or(text.len(), |(offset, _, _)| *offset);
    Some(text[start..end].trim_end())
}

/// The section about an item: its heading starts with the id (`### F1 — Slow query`). A heading
/// that only names it (`## After F1`) is about something else.
pub fn item_section<'a>(text: &'a str, item: &str) -> Option<&'a str> {
    section(text, |title| starts_with_id(title, item))
}

fn starts_with_id(title: &str, id: &str) -> bool {
    let title = title.trim_start_matches(|c: char| !c.is_alphanumeric());
    let Some((start, rest)) = title.split_at_checked(id.len()) else {
        return false;
    };
    // `12.` ends the id, `12.5` is another one.
    let after = rest.strip_prefix('.').unwrap_or(rest).chars().next();
    let ends = after.is_none_or(|c| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')));
    !id.is_empty() && start.eq_ignore_ascii_case(id) && ends
}

pub fn named_section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let name = name.trim().trim_start_matches('#').trim();
    section(text, |title| title.eq_ignore_ascii_case(name)).or_else(|| {
        let name = name.to_lowercase();
        section(text, |title| title.to_lowercase().contains(&name))
    })
}
