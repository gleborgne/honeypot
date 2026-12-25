//! Dictation: the person speaks, the text appears in the field.
//!
//! A program of its own, `honeypot-listener`, opens the microphone and runs the speech model: the
//! model takes about 1 GB of memory, and a broken model file ends the program that reads it. The
//! app starts it, writes [`Command`]s to it and reads [`Event`]s, one JSON object per line.
//!
//! This crate is what both sides share. It opens no microphone and runs no model.

mod choice;
mod field;
mod models;
mod protocol;
mod segments;
mod session;

pub use choice::{Choice, InUse};
pub use field::{Edit, Spoken};
pub use models::{Files, KNOWN, Model, ModelFile, folder_of, installed, known, model_files};
pub use protocol::{Command, Device, Event, Problem};
pub use segments::{Cut, FRAME, SAMPLE_RATE, Segmenter};
pub use session::{Listener, ListenerSpec, PROGRAM};
