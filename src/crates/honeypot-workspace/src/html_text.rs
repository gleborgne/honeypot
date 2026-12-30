//! The HTML of a ticket (Azure DevOps keeps its texts so) as Markdown: paragraphs, titles, lists,
//! links, pictures and code. What it does not know loses its tags and keeps its words.

/// Tags that start on a line of their own.
const BLOCKS: [&str; 9] = [
    "div", "tr", "table", "section", "article", "dl", "dt", "dd", "header",
];

pub(crate) fn markdown(html: &str) -> String {
    let mut out = Writer::default();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.text(&rest[..at]);
        rest = &rest[at..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let is_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        let end = is_tag.then(|| tag_end(rest)).flatten();
        let Some(end) = end else {
            out.text("<");
            rest = &rest[1..];
            continue;
        };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let (closing, tag) = match tag.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, tag),
        };
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !closing && (name == "script" || name == "style") {
            let lower = rest.to_ascii_lowercase();
            let end = lower.find(&format!("</{name}")).unwrap_or(rest.len());
            rest = &rest[end..];
            continue;
        }
        out.tag(&name, tag, closing);
    }
    out.text(rest);
    out.done()
}

/// Where a tag ends: a `>` in a quoted value is not it.
fn tag_end(html: &str) -> Option<usize> {
    let mut quote = None;
    for (at, c) in html.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '>' => return Some(at),
            None => {}
        }
    }
    None
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let starts = lower[..at].ends_with(|c: char| c.is_whitespace());
        let Some(value) = tag[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        if !starts {
            continue;
        }
        let value = value.trim_start();
        let quoted = ['"', '\''].into_iter().find(|q| value.starts_with(*q));
        let value = match quoted {
            Some(quote) => value[1..].split(quote).next(),
            None => value.split_whitespace().next(),
        };
        return value.map(entities);
    }
    None
}

#[derive(Default)]
struct Writer {
    out: String,
    /// The lists it is in; the number of the next line of an ordered one.
    lists: Vec<Option<u32>>,
    links: Vec<Option<String>>,
    /// In a `<pre>`: spaces and line breaks count.
    raw: bool,
    /// A space to write before the next word.
    space: bool,
    /// Where the mark just opened starts, until a word follows it.
    opened: Option<usize>,
}

impl Writer {
    fn text(&mut self, text: &str) {
        let text = entities(text);
        if self.raw {
            self.out.push_str(&text);
            self.opened = None;
            return;
        }
        for c in text.chars() {
            if c.is_whitespace() {
                self.space = true;
                continue;
            }
            self.settle_space();
            self.out.push(c);
        }
    }

    /// Before what follows, or before the mark just opened.
    fn settle_space(&mut self) {
        let at = self.opened.take().unwrap_or(self.out.len());
        let before = &self.out[..at];
        let starts = before.is_empty() || before.ends_with(char::is_whitespace);
        if std::mem::take(&mut self.space) && !starts {
            self.out.insert(at, ' ');
        }
    }

    /// At least `n` line breaks before what follows.
    fn lines(&mut self, n: usize) {
        self.space = false;
        self.opened = None;
        let kept = self.out.trim_end_matches(' ').len();
        self.out.truncate(kept);
        if self.out.is_empty() {
            return;
        }
        let there = self.out.len() - self.out.trim_end_matches('\n').len();
        for _ in there..n {
            self.out.push('\n');
        }
    }

    /// A mark around words: the space goes outside of it.
    fn mark(&mut self, mark: &str, closing: bool) {
        if self.raw {
            return;
        }
        if closing {
            // Nothing in it: the mark goes away.
            if let Some(at) = self.opened.take() {
                self.out.truncate(at);
                return;
            }
            self.out.push_str(mark);
        } else {
            self.settle_space();
            self.opened = Some(self.out.len());
            self.out.push_str(mark);
        }
    }

    fn tag(&mut self, name: &str, tag: &str, closing: bool) {
        match name {
            "br" if self.raw => self.out.push('\n'),
            "br" => {
                self.space = false;
                // A mark holds words, not the end of a line.
                match &mut self.opened {
                    Some(at) => {
                        self.out.insert(*at, '\n');
                        *at += 1;
                    }
                    None => self.out.push('\n'),
                }
            }
            "p" | "blockquote" => self.lines(2),
            "hr" => {
                self.lines(2);
                self.out.push_str("---");
                self.lines(2);
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.lines(2);
                if !closing {
                    let level = usize::from(name.as_bytes()[1] - b'0');
                    self.out.push_str(&"#".repeat(level));
                    self.out.push(' ');
                }
            }
            "ul" | "ol" => {
                if closing {
                    self.lists.pop();
                } else {
                    self.lists.push((name == "ol").then_some(1));
                }
                self.lines(if self.lists.len() > usize::from(!closing) {
                    1
                } else {
                    2
                });
            }
            "li" if !closing => {
                self.lines(1);
                let depth = self.lists.len().saturating_sub(1);
                self.out.push_str(&"   ".repeat(depth));
                match self.lists.last_mut() {
                    Some(Some(number)) => {
                        self.out.push_str(&format!("{number}. "));
                        *number += 1;
                    }
                    _ => self.out.push_str("- "),
                }
            }
            "td" | "th" if closing => {
                self.space = false;
                self.out.push_str(" | ");
            }
            "b" | "strong" => self.mark("**", closing),
            "i" | "em" => self.mark("*", closing),
            "code" => self.mark("`", closing),
            "pre" => {
                if closing {
                    self.raw = false;
                    self.lines(1);
                    self.out.push_str("```");
                } else {
                    self.lines(2);
                    self.out.push_str("```\n");
                    self.raw = true;
                }
                if closing {
                    self.lines(2);
                }
            }
            "a" if !closing => {
                let href = attribute(tag, "href").filter(|to| to.starts_with("http"));
                if href.is_some() {
                    self.settle_space();
                    self.out.push('[');
                }
                self.links.push(href);
            }
            "a" => {
                if let Some(Some(to)) = self.links.pop() {
                    self.out.push_str(&format!("]({to})"));
                }
            }
            "img" => {
                if let Some(from) = attribute(tag, "src").filter(|from| from.starts_with("http")) {
                    let alt = attribute(tag, "alt").unwrap_or_default();
                    self.settle_space();
                    self.out.push_str(&format!("![{alt}]({from})"));
                }
            }
            // In a line of a list, a block says nothing more.
            name if BLOCKS.contains(&name) && !self.after_bullet() => self.lines(1),
            _ => {}
        }
    }

    /// Nothing was written yet on this line of a list.
    fn after_bullet(&self) -> bool {
        let line = self.out.rsplit('\n').next().unwrap_or_default().trim();
        !self.lists.is_empty() && (line == "-" || line.strip_suffix('.').is_some_and(is_number))
    }

    /// No line ends with a space, no more than one empty line.
    fn done(self) -> String {
        let mut out = String::with_capacity(self.out.len());
        let mut empty = 0;
        for line in self.out.lines().map(str::trim_end) {
            empty = if line.is_empty() { empty + 1 } else { 0 };
            if empty < 2 {
                out.push_str(line);
                out.push('\n');
            }
        }
        out.trim_matches('\n').to_owned()
    }
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// `&amp;` gives `&`. An entity it does not know stays as it is.
fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest[1..].split_once(';').filter(|(name, _)| {
            !name.is_empty()
                && name.len() < 10
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
        });
        match named.and_then(|(name, after)| Some((entity(name)?, after))) {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

fn entity(name: &str) -> Option<char> {
    if let Some(code) = name.strip_prefix('#') {
        let code = match code.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => code.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "eacute" => 'é',
        "egrave" => 'è',
        "ecirc" => 'ê',
        "agrave" => 'à',
        "acirc" => 'â',
        "ccedil" => 'ç',
        "ugrave" => 'ù',
        "ocirc" => 'ô',
        "icirc" => 'î',
        "rsquo" => '’',
        "lsquo" => '‘',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "hellip" => '…',
        "ndash" => '–',
        "mdash" => '—',
        "euro" => '€',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::markdown;

    #[test]
    fn the_blocks_of_a_ticket_become_markdown() {
        for (html, said) in [
            ("<div>One</div><div>Two<br></div>", "One\nTwo"),
            (
                "<p>One</p>\n<p>Two &amp; three&nbsp;!</p>",
                "One\n\nTwo & three !",
            ),
            ("a<b><br></b>b<b><br>c</b>", "a\nb\n**c**"),
            ("<h2>Steps</h2><p>go</p>", "## Steps\n\ngo"),
            (
                "Do:<ul><li><div>a</div></li><li>b<ol><li>c</li><li>d</li></ol></li></ul>end",
                "Do:\n\n- a\n- b\n   1. c\n   2. d\n\nend",
            ),
            ("a <b> very </b>big <i></i>one", "a **very** big one"),
            ("a<i><b>b</b></i> <b><i></i>c</b>", "a***b*** **c**"),
            (
                "see <a class='x' href=\"https://a.b/?x=1&amp;y=2\">this</a>.",
                "see [this](https://a.b/?x=1&y=2).",
            ),
            (
                "<img alt=\"a > b\" src=\"https://a.b/c.png\">",
                "![a > b](https://a.b/c.png)",
            ),
            ("<pre>a\n  b &lt; c</pre>", "```\na\n  b < c\n```"),
            (
                "1 < 2 &unknown; <!-- hidden --><style>p{}</style>x",
                "1 < 2 &unknown; x",
            ),
            ("plain", "plain"),
            ("", ""),
        ] {
            assert_eq!(markdown(html), said, "{html}");
        }
    }

    #[test]
    fn a_broken_text_is_read_to_its_end() {
        for html in [
            "<",
            "<div",
            "a <b",
            "&",
            "&#xFFFFFFFF;",
            "</ul></a></li>",
            "<!--",
            "é<é",
        ] {
            let _ = markdown(html);
        }
    }
}
