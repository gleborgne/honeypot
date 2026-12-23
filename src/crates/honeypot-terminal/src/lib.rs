//! A terminal: a shell started in a folder ([`Session`]), what its screen shows ([`Screen`]), and
//! what each key sends to it ([`keys`]).
//!
//! No drawing here: the app gives the colours ([`Palette`]) and paints the rows.

mod colors;
pub mod keys;
mod running;
mod screen;
mod session;
mod shell;

pub use colors::Palette;
pub use running::Watch;
pub use screen::{Cursor, CursorShape, Fill, Piece, Row, Run, Screen};
pub use session::{Session, Size, Spot, Start, Step, TerminalError};
