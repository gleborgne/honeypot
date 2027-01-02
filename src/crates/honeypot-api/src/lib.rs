//! What travels between the service and its clients (the app, the phones), written once: the service
//! fills these types and `honeypot-client` reads them, so a field changed on one side does not
//! compile on the other.
//!
//! A client may meet an older service: a field added later is a `#[serde(default)]`. When a client
//! reads only a part of an answer, or reads it in another shape, it keeps a type of its own.

pub mod changes;
pub mod documents;
pub mod logbook;
pub mod patch;
pub mod places;
pub mod points;
pub mod roles;
pub mod settings;
pub mod tasks;
pub mod team;
pub mod tries;

#[cfg(test)]
mod tests;
