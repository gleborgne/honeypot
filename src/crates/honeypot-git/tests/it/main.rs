//! Integration tests of `honeypot-git`, in one program so Cargo links once and runs all
//! modules in parallel.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod changes;
mod common;
mod git;
mod online;
mod place_state;
mod places;
mod versions;
