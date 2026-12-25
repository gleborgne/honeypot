//! Where the spoken text goes in a field.
//!
//! The text of a segment is written at the cursor, then replaced each time the model hears it
//! better. The person can go on typing meanwhile: the place follows. Once they touch the spoken
//! words themselves, these are theirs, and the rest of that segment is not written.

use std::ops::Range;

/// A change to make in the field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The bytes to replace.
    pub range: Range<usize>,
    pub text: String,
    /// The selection after the change.
    pub select: Range<usize>,
}

/// What a dictation wrote in one field.
#[derive(Debug, Default)]
pub struct Spoken {
    current: Option<Current>,
    /// The segments under this number are over.
    next: u32,
}

#[derive(Debug)]
struct Current {
    segment: u32,
    /// Where its text is; `None`: the person changed it.
    range: Option<Range<usize>>,
    /// The whole field after the last change made here.
    field: String,
}

impl Spoken {
    /// The change that writes `text`, the words of `segment`, in a field that holds `field` with
    /// `selection` selected. `done`: they will not change any more.
    pub fn write(
        &mut self,
        segment: u32,
        text: &str,
        done: bool,
        field: &str,
        selection: Range<usize>,
    ) -> Option<Edit> {
        if segment < self.next {
            return None;
        }
        let known = self.current.take().filter(|c| c.segment == segment);
        if done {
            self.next = segment + 1;
        }
        let place = match &known {
            Some(c) => c
                .range
                .clone()
                .and_then(|range| follow(&c.field, field, range)),
            // The place is taken with the first word.
            None if text.trim().is_empty() => return None,
            None => Some(inside(field, &selection)),
        };
        let Some(range) = place else {
            self.keep(done, segment, None, field.to_owned());
            return None;
        };
        let text = spaced(text.trim(), &field[..range.start], &field[range.end..]);
        let end = range.start + text.len();
        let mut after = field.to_owned();
        after.replace_range(range.clone(), &text);
        let changed = after != field;
        self.keep(done, segment, Some(range.start..end), after);
        changed.then(|| Edit {
            select: match known {
                Some(_) => moved(&selection, &range, end),
                None => end..end,
            },
            range,
            text,
        })
    }

    fn keep(&mut self, done: bool, segment: u32, range: Option<Range<usize>>, field: String) {
        self.current = (!done).then_some(Current {
            segment,
            range,
            field,
        });
    }
}

/// `range` within `field`, on whole characters.
fn inside(field: &str, range: &Range<usize>) -> Range<usize> {
    let whole = |at: usize| {
        let mut at = at.min(field.len());
        while !field.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let start = whole(range.start);
    start..whole(range.end).max(start)
}

/// Where the words at `range` of `old` are in `new`. `None`: they changed.
fn follow(old: &str, new: &str, range: Range<usize>) -> Option<Range<usize>> {
    if old == new {
        return Some(range);
    }
    let same = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        pairs
            .take_while(|(a, b)| a == b)
            .map(|(c, _)| c.len_utf8())
            .sum()
    };
    let head = same(&mut old.chars().zip(new.chars()));
    let tail = same(&mut old[head..].chars().rev().zip(new[head..].chars().rev()));
    if head >= range.end {
        return Some(range);
    }
    // A change that ends before them moves them by its length.
    let changed_to = old.len() - tail;
    (changed_to <= range.start).then(|| {
        let shift = |at: usize| at - changed_to + new.len() - tail;
        shift(range.start)..shift(range.end)
    })
}

/// The selection once the text at `range` ends at `end` instead.
fn moved(selection: &Range<usize>, range: &Range<usize>, end: usize) -> Range<usize> {
    let at = |at: usize| {
        if at >= range.end {
            at - range.end + end
        } else if at <= range.start {
            at
        } else {
            end
        }
    };
    at(selection.start)..at(selection.end)
}

/// The words with the spaces that keep them apart from the words around.
fn spaced(text: &str, before: &str, after: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let joins = |c: char| c.is_whitespace() || "([{«\"'’/".contains(c);
    let mut out = String::new();
    if before.chars().next_back().is_some_and(|c| !joins(c))
        && !text.starts_with([',', '.', ')', ']'])
    {
        out.push(' ');
    }
    out.push_str(text);
    if after.chars().next().is_some_and(char::is_alphanumeric) {
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A field with its selection, as the app has it.
    struct Field {
        text: String,
        selection: Range<usize>,
        spoken: Spoken,
    }

    impl Field {
        fn new(text: &str, cursor: usize) -> Self {
            Self {
                text: text.into(),
                selection: cursor..cursor,
                spoken: Spoken::default(),
            }
        }

        fn say(&mut self, segment: u32, text: &str, done: bool) -> &str {
            let selection = self.selection.clone();
            if let Some(edit) = self
                .spoken
                .write(segment, text, done, &self.text, selection)
            {
                self.text.replace_range(edit.range, &edit.text);
                self.selection = edit.select;
            }
            &self.text
        }

        fn type_at(&mut self, at: usize, text: &str) {
            self.text.insert_str(at, text);
            self.selection = at + text.len()..at + text.len();
        }
    }

    #[test]
    fn words_replace_themselves_then_the_next_sentence_follows() {
        let mut f = Field::new("", 0);
        assert_eq!(f.say(0, "Bon", false), "Bon");
        assert_eq!(f.say(0, "Bonjour à", false), "Bonjour à");
        assert_eq!(f.say(0, " Bonjour à tous.", true), "Bonjour à tous.");
        assert_eq!(f.say(1, "Ça va ?", true), "Bonjour à tous. Ça va ?");
        assert_eq!(f.selection, f.text.len()..f.text.len());
    }

    #[test]
    fn a_late_text_of_a_finished_segment_is_ignored() {
        let mut f = Field::new("", 0);
        f.say(0, "Fini.", true);
        assert_eq!(f.say(0, "Fin", false), "Fini.");
    }

    #[test]
    fn words_go_at_the_cursor_and_replace_the_selection() {
        let mut f = Field::new("un trois", 3);
        assert_eq!(f.say(0, "deux", true), "un deux trois");
        let mut f = Field::new("été gris", 0);
        f.selection = 0..5;
        assert_eq!(f.say(0, "hiver", true), "hiver gris");
    }

    #[test]
    fn typing_elsewhere_meanwhile_is_kept() {
        let mut f = Field::new("Liste :", 7);
        f.say(0, "du", false);
        f.type_at(0, "É. ");
        assert_eq!(f.say(0, "du pain", false), "É. Liste : du pain");
        // The cursor stays where the person types.
        assert_eq!(f.selection, 4..4);
        let end = f.text.len();
        f.type_at(end, " !");
        assert_eq!(
            f.say(0, "du pain frais", true),
            "É. Liste : du pain frais !"
        );
    }

    #[test]
    fn words_the_person_corrected_are_theirs() {
        let mut f = Field::new("", 0);
        f.say(0, "le chat", false);
        f.type_at(3, "petit ");
        assert_eq!(f.say(0, "le chat dort", false), "le petit chat");
        assert_eq!(f.say(0, "le chat dort.", true), "le petit chat");
        f.selection = 13..13;
        assert_eq!(f.say(1, "Bien.", true), "le petit chat Bien.");
    }

    #[test]
    fn a_sent_message_does_not_come_back() {
        let mut f = Field::new("", 0);
        f.say(0, "Envoie", false);
        f.text.clear();
        f.selection = 0..0;
        assert_eq!(f.say(0, "Envoie ça", true), "");
    }

    #[test]
    fn a_noise_writes_nothing() {
        let mut f = Field::new("a", 1);
        assert_eq!(f.say(0, "", true), "a");
        f.say(1, "euh", false);
        assert_eq!(f.say(1, "", true), "a");
    }
}
