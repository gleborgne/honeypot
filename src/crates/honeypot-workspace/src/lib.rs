//! Where the agents of a task work, and everything HoneyPot does to those places:
//!
//! - [`workspace`]: one directory (or worktree) per repository, and the checkpoints (§8);
//! - [`marks`]: the code around a `human_gate`, and what changed since;
//! - [`lost`]: the code of a run whose worktree is gone, read in the Git history;
//! - [`release`]: what a finished or deleted run leaves behind, and the work at risk;
//! - [`places`], [`place_files`]: the directories of a task and their files, for a client;
//! - [`actions`]: shell commands and the contract of the git host (push, pull request);
//! - [`git_host`], [`remote`]: the real one, and which site a remote is on;
//! - [`tickets`]: the tickets of GitHub and Azure DevOps, read to make tasks;
//! - [`git_env`]: the git settings given to the processes started there.
//!
//! No agent, no scheduler, no journal here: the engine decides *when*, this crate does it.
//! The git commands themselves live in `honeypot-git`.

pub mod actions;
pub mod error;
pub mod git_env;
pub mod git_host;
mod html_text;
mod last_copy;
pub mod lost;
pub mod marks;
pub mod place_files;
pub mod places;
pub mod point_marks;
mod pulls;
pub mod release;
pub mod remote;
pub mod tickets;
pub mod workspace;

pub use error::WorkspaceError;
