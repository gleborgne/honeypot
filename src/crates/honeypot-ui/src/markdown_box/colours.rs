//! The kit parses drafts up to 64 KiB synchronously, including cold grammar setup.
//! Keep the editor and its Markdown commands, but parse only after a pause, off the UI thread.

use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope,
};
use gpui_kit::{Context, HighlightStyle, SharedString, Task, Window};
use honeypot_syntax::{Mark, Word, markdown};

const PAUSE: Duration = Duration::from_millis(150);

type Marks = Vec<(Range<usize>, Mark)>;

#[derive(Default)]
pub(super) struct Colours {
    marks: Rc<RefCell<Marks>>,
    pending: Option<Task<()>>,
}

impl InputHighlighter for Colours {
    fn language(&self) -> SharedString {
        "markdown".into()
    }

    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        // Dropping the previous task also prevents an older parse from publishing its result.
        self.pending = None;
        if let Some(edit) = edit {
            shift(
                &mut self.marks.borrow_mut(),
                edit.start_byte..edit.old_end_byte,
                edit.new_end_byte,
            );
        } else {
            self.marks.borrow_mut().clear();
        }
        if text.len() == 0 {
            return;
        }

        let marks = self.marks.clone();
        let snapshot = text.clone();
        self.pending = Some(cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(PAUSE).await;
            let parsed = cx
                .background_executor()
                .spawn(async move { markdown(&snapshot.to_string()) })
                .await;
            let _ = editor.update(cx, |_, cx| {
                marks.replace(parsed);
                cx.notify();
            });
        }));
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        if range.is_empty() {
            return Vec::new();
        }
        let marks = self.marks.borrow();
        let first = marks.partition_point(|(span, _)| span.end <= range.start);
        let mut runs = Vec::new();
        let mut cursor = range.start;
        for (span, mark) in &marks[first..] {
            if span.start >= range.end {
                break;
            }
            if cursor < span.start {
                runs.push((cursor..span.start, HighlightStyle::default()));
            }
            cursor = span.end.min(range.end);
            let name = match mark {
                Mark::Bold => "emphasis.strong",
                Mark::Italic => "emphasis",
                Mark::Colour(Word::Keyword) => "keyword",
                Mark::Colour(Word::String) => "string",
                Mark::Colour(Word::Comment) => "comment",
                Mark::Colour(Word::Value) => "constant",
                Mark::Colour(Word::Type) => "type",
                Mark::Colour(Word::Function) => "function",
                Mark::Colour(Word::Property) => "property",
            };
            runs.push((
                span.start.max(range.start)..cursor,
                resolver.style(name).unwrap_or_default(),
            ));
        }
        if cursor < range.end {
            runs.push((cursor..range.end, HighlightStyle::default()));
        }
        runs
    }

    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

/// Preserve runs outside the edit, including their UTF-8 boundaries. Typing at the end
/// of a long draft never walks the earlier runs.
fn shift(marks: &mut Marks, old: Range<usize>, new_end: usize) {
    let first = marks.partition_point(|(span, _)| span.end <= old.start);
    let after = marks.partition_point(|(span, _)| span.start < old.end);
    marks.drain(first..after);
    for (span, _) in &mut marks[first..] {
        span.start = span.start - old.end + new_end;
        span.end = span.end - old.end + new_end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{AppContext, TestAppContext};

    #[gpui_kit::test]
    fn a_burst_only_publishes_the_last_draft_after_a_pause(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let cx = cx.add_empty_window();
        let editor = cx.update(|window, cx| cx.new(|cx| EditorState::new(window, cx)));
        let mut colours = Colours::default();
        for draft in ["*old*", "**été**"] {
            cx.update(|window, cx| {
                editor.update(cx, |_, cx| {
                    colours.update(None, &Rope::from_str(draft), false, window, cx);
                });
            });
            cx.run_until_parked();
            cx.background_executor.advance_clock(PAUSE / 2);
            cx.run_until_parked();
            assert!(colours.marks.borrow().is_empty());
        }
        cx.background_executor.advance_clock(PAUSE);
        cx.run_until_parked();
        assert_eq!(*colours.marks.borrow(), markdown("**été**"));
    }

    #[test]
    fn styles_cover_the_visible_range_including_unstyled_gaps() {
        struct Theme;
        impl HighlightStyleResolver for Theme {
            fn style(&self, _: &str) -> Option<HighlightStyle> {
                None
            }
        }
        let colours = Colours::default();
        colours
            .marks
            .replace(vec![(0..4, Mark::Bold), (6..9, Mark::Italic)]);
        let spans = |range| {
            colours
                .styles(&range, &Theme)
                .into_iter()
                .map(|(r, _)| r)
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(2..7), vec![2..4, 4..6, 6..7]);
        assert_eq!(spans(4..10), vec![4..6, 6..9, 9..10]);
        assert!(spans(3..3).is_empty());
    }

    #[test]
    fn only_untouched_marks_survive_typing_and_deletion() {
        let mut marks = vec![
            (0..2, Mark::Bold),
            (4..8, Mark::Italic),
            (10..14, Mark::Bold),
        ];
        shift(&mut marks, 5..5, 9);
        assert_eq!(marks, vec![(0..2, Mark::Bold), (14..18, Mark::Bold)]);
        shift(&mut marks, 2..14, 2);
        assert_eq!(marks, vec![(0..2, Mark::Bold), (2..6, Mark::Bold)]);
        shift(&mut marks, 0..6, 0);
        assert!(marks.is_empty());
    }
}
