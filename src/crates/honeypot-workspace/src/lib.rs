//! Where the agents of a task work, and everything HoneyPot does to those places:
//!
//! - [`workspace`]: one directory (or worktree) per repository, and the checkpoints (§8);
//! - [`release`]: what a finished or deleted run leaves behind, and the work at risk;
//! - [`places`], [`place_files`]: the directories of a task and their files, for a client;
//! - [`actions`]: shell commands and the git host (push, pull request);
//! - [`git_env`]: the git settings given to the processes started there.
//!
//! No agent, no scheduler, no journal here: the engine decides *when*, this crate does it.
//! The git commands themselves live in `honeypot-git`.

pub mod actions;
pub mod error;
pub mod git_env;
pub mod place_files;
pub mod places;
pub mod release;
pub mod workspace;

pub use error::WorkspaceError;
