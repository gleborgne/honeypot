//! The integration tests, in one program: linking one binary per file was most of the build.
//! A new test file is a new `mod` here.

#![allow(clippy::unwrap_used)]

mod accounts;
mod afterword;
mod agent_control;
mod agent_mail;
mod agent_review;
mod chat;
mod chat_control;
mod child_failures;
mod commands;
mod common;
mod control;
mod engine;
mod gates_loops;
mod hand_edits;
mod hold;
mod lanes;
#[cfg(windows)]
mod long_paths;
mod mail_between_runs;
mod mail_delivery;
mod mail_races;
mod mcp_e2e;
mod messages;
mod on_error;
mod other_harness;
mod permissions;
mod planned_choices;
mod planned_restart;
mod planned_team;
mod point_marks;
mod quota;
mod rouse;
mod run_checks;
mod runs;
mod sign_in;
mod supervised;
mod task_attachments;
mod team;
mod tokens;
mod workspace;
mod worktrees;
