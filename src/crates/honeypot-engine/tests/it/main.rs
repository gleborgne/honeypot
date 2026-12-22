//! The integration tests, in one program: linking one binary per file was most of the build.
//! A new test file is a new `mod` here.

#![allow(clippy::unwrap_used)]

mod chat;
mod common;
mod control;
mod engine;
mod gates_loops;
mod lanes;
#[cfg(windows)]
mod long_paths;
mod mcp_e2e;
mod messages;
mod on_error;
mod permissions;
mod quota;
mod run_checks;
mod runs;
mod supervised;
mod task_attachments;
mod team;
mod workspace;
mod worktrees;
