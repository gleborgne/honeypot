//! Integration tests of `honeypot-harness`, in one program so Cargo links once and runs all
//! harness suites in parallel.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod antigravity_process;
mod claude_background;
mod claude_control;
mod claude_process;
mod codex_no_tools;
mod codex_process;
mod pi_process;
