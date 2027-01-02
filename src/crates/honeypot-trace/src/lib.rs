//! Performance traces, written in the debug mode only.
//!
//! The journals say **what** happened, with the time. These traces add what they leave out: why an
//! agent was woken up, what HoneyPot itself gave it to read, how long it waited for its slot, when
//! the note of a batch came after the work, what Git and the API cost.
//!
//! - Files of their own (`traces/` in the data folder), never read by the app: they can be deleted
//!   at any time.
//! - Ids, names and sizes only. Never a text, a command line, a path or an address: a name that
//!   is not plain is written [`OTHER`].
//! - Bounded: [`Limits`]. What is called all the time (Git, the API, the journals) is added up
//!   ([`What::Calls`]), not written call by call.
//! - Nothing waits for them: a [`Tracer`] hands its lines to a thread of its own, and loses them
//!   ([`What::Lost`]) rather than hold up an agent.

mod line;
mod names;
mod read;
mod sink;
pub mod summary;

pub use line::{AgentWork, Cause, Family, Line, NoteEnd, SessionStart, ToolUse, TurnEnd, What};
pub use names::OTHER;
pub use read::{Reading, read};
pub use sink::{Limits, Tracer};
