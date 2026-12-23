//! A terminal: a shell started in a folder ([`Session`]), what its screen shows ([`Screen`]), what
//! each key and the mouse send to it ([`keys`], [`Mouse`]), and what is found in its text
//! ([`Finder`], [`Link`]).
//!
//! No drawing here: the app gives the colours ([`Palette`]) and paints the rows.

mod colors;
pub mod keys;
mod links;
mod mouse;
mod running;
mod screen;
mod search;
mod session;
mod shell;

pub use colors::Palette;
pub use links::Link;
pub use mouse::{Act, Button, Mouse};
pub use running::Watch;
pub use screen::{Cursor, CursorShape, Fill, Piece, Row, Run, Screen};
pub use search::Finder;
pub use session::{Session, Size, Spot, Start, Step, TerminalError};
