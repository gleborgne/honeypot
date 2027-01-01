//! The colours of the code on screen: files, changes, diffs, and the editors of the toolbox.
//!
//! A big file takes a moment to read, so it happens away from the window thread: the lines show
//! at once in the colour of the text, then get their colours.

use std::cell::Cell;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use gpui_kit::component::Theme as KitTheme;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::*;
use honeypot_client::{DiffData, DiffKind, DiffLine};
use honeypot_syntax::{Pieces, Side, Word, paint};
use honeypot_ui::theme::{self, c};
use honeypot_view::theme::{Theme, active};

type Job = Box<dyn FnOnce() -> Vec<Pieces> + Send>;

/// The colours of a list of lines. The reading starts when the list is drawn.
#[derive(Default)]
pub struct CodeColors {
    job: Cell<Option<Job>>,
    painted: Arc<OnceLock<Vec<Pieces>>>,
}

impl CodeColors {
    fn later(job: impl FnOnce() -> Vec<Pieces> + Send + 'static) -> Self {
        Self {
            job: Cell::new(Some(Box::new(job))),
            painted: Arc::default(),
        }
    }

    /// The colours of `lines`, all from the file `path`.
    pub fn of_file(path: &str, lines: &[DiffLine]) -> Self {
        let (path, lines) = (path.to_owned(), lines.to_vec());
        Self::later(move || paint_lines(&path, &lines))
    }

    /// The colours of the changes of a file. The whole file knows better than its changes where a
    /// long comment starts, so the lines it still has take their colours from it.
    pub fn of_changes(path: &str, changes: &[DiffLine], whole: &[DiffLine]) -> Self {
        let (path, changes, whole) = (path.to_owned(), changes.to_vec(), whole.to_vec());
        Self::later(move || {
            let mut painted = paint_lines(&path, &changes);
            let file = paint_lines(&path, &whole);
            for (line, pieces) in changes.iter().zip(&mut painted) {
                let at = line.new_no.and_then(|n| (n as usize).checked_sub(1));
                if let Some(at) =
                    at.filter(|at| whole.get(*at).is_some_and(|w| w.text == line.text))
                {
                    pieces.clone_from(&file[at]);
                }
            }
            painted
        })
    }

    /// The colours of `viewmodel::flatten_diff`: a line with the path, then those of the file.
    pub fn of_diff(diff: &DiffData) -> Self {
        let diff = diff.clone();
        Self::later(move || {
            let files = diff.files.iter();
            files
                .flat_map(|file| {
                    std::iter::once(Pieces::new()).chain(paint_lines(&file.path, &file.lines))
                })
                .collect()
        })
    }

    /// Starts the reading, the first time. The window is drawn again at the end.
    pub fn start(&self, cx: &mut App) {
        let Some(job) = self.job.take() else {
            return;
        };
        let painted = self.painted.clone();
        let work = cx.background_executor().spawn(async move {
            let _ = painted.set(job());
        });
        cx.spawn(async move |cx| {
            work.await;
            cx.update(|cx| cx.refresh_windows());
        })
        .detach();
    }

    /// The text of the line `ix`, in colours once they are known.
    pub fn text(&self, ix: usize, text: &str) -> StyledText {
        self.text_marked(ix, text, None)
    }

    /// [`Self::text`], with some of it on a ground of its own.
    pub fn text_marked(
        &self,
        ix: usize,
        text: &str,
        mark: Option<(Range<usize>, Hsla)>,
    ) -> StyledText {
        let pieces = self.painted.get().and_then(|lines| lines.get(ix));
        let styles = pieces.into_iter().flatten().map(|(range, word)| {
            let color = c(word_color(*word));
            (range.clone(), HighlightStyle::color(color))
        });
        let marks = mark.map(|(range, ground)| {
            let style = HighlightStyle {
                background_color: Some(ground),
                ..Default::default()
            };
            (range, style)
        });
        StyledText::new(text.to_owned()).with_highlights(combine_highlights(styles, marks))
    }
}

fn paint_lines(path: &str, lines: &[DiffLine]) -> Vec<Pieces> {
    let lines: Vec<_> = lines
        .iter()
        .map(|line| {
            let side = match line.kind {
                DiffKind::Context => Side::Both,
                DiffKind::Added => Side::New,
                DiffKind::Removed => Side::Old,
                DiffKind::Hunk => Side::Gap,
            };
            (side, line.text.as_str())
        })
        .collect();
    paint(path, &lines)
}

fn word_color(word: Word) -> theme::Color {
    match word {
        Word::Keyword => theme::CODE_KEYWORD,
        Word::String => theme::CODE_STRING,
        Word::Comment => theme::CODE_COMMENT,
        Word::Value => theme::CODE_VALUE,
        Word::Type => theme::CODE_TYPE,
        Word::Function => theme::CODE_FUNCTION,
        Word::Property => theme::CODE_PROPERTY,
    }
}

/// Gives the same colours to the editors and to the code blocks of the Markdown texts.
pub fn set_editor_colors(cx: &mut App) {
    // A test reads these colours: they cannot fail in the app.
    if let Some(colors) = editor_colors(&active()) {
        KitTheme::update(cx, |theme| theme.highlight_theme = Arc::new(colors));
    }
}

fn editor_colors(theme: &Theme) -> Option<HighlightTheme> {
    let names = [
        ("keyword", Word::Keyword),
        ("preproc", Word::Keyword),
        ("tag", Word::Keyword),
        ("title", Word::Keyword),
        ("variable.special", Word::Keyword),
        ("string", Word::String),
        ("string.regex", Word::String),
        ("text.literal", Word::String),
        ("comment", Word::Comment),
        ("comment.doc", Word::Comment),
        ("string.escape", Word::Value),
        ("number", Word::Value),
        ("boolean", Word::Value),
        ("constant", Word::Value),
        ("type", Word::Type),
        ("function", Word::Function),
        ("property", Word::Property),
        ("attribute", Word::Property),
    ];
    let mut syntax: serde_json::Map<_, _> = names
        .into_iter()
        .map(|(name, word)| {
            let color = format!("#{:06X}", theme.color(word_color(word)));
            (name.to_owned(), serde_json::json!({ "color": color }))
        })
        .collect();
    syntax.insert(
        "emphasis".into(),
        serde_json::json!({ "font_style": "italic" }),
    );
    syntax.insert(
        "emphasis.strong".into(),
        serde_json::json!({ "font_weight": 700 }),
    );
    let base = if theme.dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    let mut colors = HighlightTheme::clone(&base);
    colors.style.syntax = serde_json::from_value(syntax.into()).ok()?;
    if theme.dark {
        // The kit would make it grey, like a field.
        colors.style.editor_background = Some(theme::raw(theme.color(theme::SURFACE)));
    }
    Some(colors)
}

#[cfg(test)]
mod tests {
    // No glob: GPUI has its own `test`.
    use super::{CodeColors, DiffData, DiffKind, DiffLine, Pieces, Word, editor_colors, theme};
    use honeypot_view::theme::Theme;

    fn line(kind: DiffKind, new_no: Option<u32>, text: &str) -> DiffLine {
        DiffLine {
            kind,
            old_no: None,
            new_no,
            text: text.into(),
        }
    }

    fn painted(colors: &CodeColors) -> Vec<Pieces> {
        colors.job.take().expect("not started")()
    }

    #[test]
    fn the_changes_know_the_comment_that_starts_above_them() {
        let whole = honeypot_view::source::file_lines("/* a\nlet b\n*/\nlet c = 1;");
        let changes = [
            line(DiffKind::Added, Some(2), "let b"),
            line(DiffKind::Removed, None, "let old = 1;"),
            line(DiffKind::Added, Some(4), "let later = 1;"),
        ];
        let colors = painted(&CodeColors::of_changes("a.rs", &changes, &whole));
        assert_eq!(colors[0], [(0..5, Word::Comment)]);
        assert_eq!(colors[1][0], (0..3, Word::Keyword));
        // The file moved on since the diff: the colours of the line itself.
        assert_eq!(colors[2].len(), 2);
    }

    #[test]
    fn the_colours_of_a_diff_follow_its_flat_lines() {
        let file = |path: &str| honeypot_client::DiffFile {
            repo: String::new(),
            path: path.into(),
            added: 1,
            removed: 0,
            lines: vec![
                line(DiffKind::Hunk, None, "@@ -1 +1 @@"),
                line(DiffKind::Added, Some(1), "return 1"),
            ],
        };
        let diff = DiffData {
            files: vec![file("a.rs"), file("notes.txt")],
        };
        let colors = painted(&CodeColors::of_diff(&diff));
        let flat = honeypot_view::viewmodel::flatten_diff(&diff);
        assert_eq!(colors.len(), flat.len());
        let with: Vec<_> = (0..flat.len())
            .filter(|ix| !colors[*ix].is_empty())
            .collect();
        assert_eq!(with, [2]);
    }

    #[test]
    fn the_editors_take_our_colours() {
        for ours in [Theme::light(), Theme::dark()] {
            let colors = editor_colors(&ours).expect("the names are known");
            let keyword = colors.style.syntax.style("keyword");
            let expected = theme::raw(ours.color(theme::CODE_KEYWORD));
            assert_eq!(keyword.and_then(|s| s.color), Some(expected));
            assert!(colors.style.syntax.style("emphasis.strong").is_some());
        }
    }
}
