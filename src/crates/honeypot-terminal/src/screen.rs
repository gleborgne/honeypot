//! What the screen shows now, ready to paint: rows of texts, each placed on its column.

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::point_to_viewport;
use alacritty_terminal::vte::ansi;

use crate::colors::{Palette, mix, readable};

/// How far a dim text goes to its background.
const DIM: f32 = 0.35;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Screen {
    /// From top to bottom.
    pub rows: Vec<Row>,
    pub cursor: Option<Cursor>,
    /// Lines of the past above the first row, and how far back the screen is.
    pub history: usize,
    pub back: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    /// Backgrounds, under the texts.
    pub fills: Vec<Fill>,
    pub pieces: Vec<Piece>,
}

impl Row {
    /// The characters of the row, blanks included.
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut column = 0;
        for piece in &self.pieces {
            text.push_str(&" ".repeat(piece.column.saturating_sub(column)));
            text.push_str(&piece.text);
            column = piece.column + piece.columns;
        }
        text
    }
}

/// `columns` cells of one colour, from `column`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fill {
    pub column: usize,
    pub columns: usize,
    pub color: u32,
}

/// Characters side by side, one per column. A wide character is alone in its piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub column: usize,
    pub columns: usize,
    pub text: String,
    pub runs: Vec<Run>,
}

/// `len` bytes of a piece that look the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Run {
    pub len: usize,
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub column: usize,
    /// Two on a wide character.
    pub columns: usize,
    pub shape: CursorShape,
    /// The character under it.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
}

pub(crate) fn read<T: EventListener>(term: &Term<T>, palette: &Palette) -> Screen {
    let content = term.renderable_content();
    let mut rows = vec![Row::default(); term.screen_lines()];
    for cell in content.display_iter {
        let Some(at) = point_to_viewport(content.display_offset, cell.point) else {
            continue;
        };
        let Some(row) = rows.get_mut(at.line) else {
            continue;
        };
        let selected = content
            .selection
            .is_some_and(|selection| selection.contains(cell.point));
        put(row, at.column.0, cell.cell, selected, palette);
    }
    let shape = match content.cursor.shape {
        ansi::CursorShape::Hidden => None,
        ansi::CursorShape::Underline => Some(CursorShape::Underline),
        ansi::CursorShape::Beam => Some(CursorShape::Bar),
        ansi::CursorShape::Block | ansi::CursorShape::HollowBlock => Some(CursorShape::Block),
    };
    let cursor = shape.and_then(|shape| {
        let at = point_to_viewport(content.display_offset, content.cursor.point)
            .filter(|at| at.line < rows.len())?;
        let cell = &term.grid()[content.cursor.point];
        Some(Cursor {
            row: at.line,
            column: at.column.0,
            columns: columns_of(cell),
            shape,
            text: cell.c.to_string(),
        })
    });
    Screen {
        rows,
        cursor,
        history: term.history_size(),
        back: content.display_offset,
    }
}

fn columns_of(cell: &Cell) -> usize {
    if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    }
}

/// Adds the cell `column` to a row filled from left to right.
fn put(row: &mut Row, column: usize, cell: &Cell, selected: bool, palette: &Palette) {
    let flags = cell.flags;
    let (mut text, mut back) = (palette.of(cell.fg), palette.of(cell.bg));
    if flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut text, &mut back);
    }
    if selected {
        back = palette.selection;
    }
    if back != palette.background {
        match row.fills.last_mut() {
            Some(last) if last.color == back && last.column + last.columns == column => {
                last.columns += 1;
            }
            _ => row.fills.push(Fill {
                column,
                columns: 1,
                color: back,
            }),
        }
    }
    let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    let lined = flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
    // A tab is one cell with the character of the tab, then blanks.
    let blank = matches!(cell.c, ' ' | '\t') && !lined;
    if flags.intersects(spacer | Flags::HIDDEN) || blank {
        return;
    }
    if flags.contains(Flags::DIM) {
        text = mix(text, back, DIM);
    }
    let mut shown = String::from(if cell.c == '\t' { ' ' } else { cell.c });
    shown.extend(cell.zerowidth().into_iter().flatten());
    let run = Run {
        len: shown.len(),
        color: readable(text, back),
        bold: flags.contains(Flags::BOLD),
        italic: flags.contains(Flags::ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strike: flags.contains(Flags::STRIKEOUT),
    };
    let columns = columns_of(cell);
    // The app places a piece one character per column: accents and wide ones are apart.
    let follows = |piece: &&mut Piece| {
        columns == 1
            && cell.zerowidth().is_none()
            && piece.columns == piece.text.chars().count()
            && piece.column + piece.columns == column
    };
    match row.pieces.last_mut().filter(follows) {
        Some(piece) => {
            piece.columns += 1;
            piece.text.push_str(&shown);
            match piece.runs.last_mut() {
                Some(last)
                    if (Run {
                        len: run.len,
                        ..*last
                    }) == run =>
                {
                    last.len += run.len
                }
                _ => piece.runs.push(run),
            }
        }
        None => row.pieces.push(Piece {
            column,
            columns,
            text: shown,
            runs: vec![run],
        }),
    }
}

#[cfg(test)]
mod tests {
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::Config;
    use alacritty_terminal::term::test::TermSize;
    use alacritty_terminal::vte::ansi::Processor;

    use super::*;
    use crate::colors::tests::LIGHT;

    fn screen(output: &str) -> Screen {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 4), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, output.as_bytes());
        read(&term, &LIGHT)
    }

    fn texts(screen: &Screen) -> Vec<String> {
        screen.rows.iter().map(Row::text).collect()
    }

    #[test]
    fn words_keep_their_column_and_their_colour() {
        let screen = screen("ab \x1b[31mred\x1b[0m\r\n    x");
        assert_eq!(texts(&screen), ["ab red", "    x", "", ""]);
        let red = &screen.rows[0].pieces[1];
        assert_eq!((red.column, red.columns), (3, 3));
        assert_eq!(red.runs[0].color, LIGHT.ansi[1]);
        assert!(screen.rows[0].fills.is_empty());
        let cursor = screen.cursor.expect("shown");
        assert_eq!((cursor.row, cursor.column), (1, 5));
    }

    #[test]
    fn the_white_text_of_a_dark_window_reads_on_white() {
        let screen = screen("\x1b[97mhello");
        assert_ne!(screen.rows[0].pieces[0].runs[0].color, 0xFFFFFF);
    }

    #[test]
    fn a_background_is_one_fill() {
        let screen = screen("\x1b[41m  a  \x1b[0m b");
        let fills = &screen.rows[0].fills;
        assert_eq!(fills.len(), 1);
        assert_eq!((fills[0].column, fills[0].columns), (0, 5));
        assert_eq!(fills[0].color, LIGHT.ansi[1]);
    }

    #[test]
    fn a_wide_character_is_alone_on_two_columns() {
        let screen = screen("a漢b");
        let places: Vec<_> = screen.rows[0]
            .pieces
            .iter()
            .map(|p| (p.column, p.columns, p.text.as_str()))
            .collect();
        assert_eq!(places, [(0, 1, "a"), (1, 2, "漢"), (3, 1, "b")]);
    }

    #[test]
    fn a_letter_and_its_accent_stay_together() {
        let screen = screen("e\u{301}f");
        assert_eq!(texts(&screen)[0], "e\u{301}f");
        assert_eq!(screen.rows[0].pieces[1].column, 1);
    }

    #[test]
    fn a_hidden_cursor_does_not_show() {
        assert_eq!(screen("\x1b[?25l").cursor, None);
    }

    #[test]
    fn the_past_is_counted() {
        let screen = screen("1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_eq!(texts(&screen), ["3", "4", "5", "6"]);
        assert_eq!((screen.history, screen.back), (2, 0));
    }
}
