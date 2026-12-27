//! The integration tests, in one program: linking one binary per file was most of the build.
//! A new test file is a new `mod` here.

#![allow(clippy::unwrap_used)]

mod accounts;
mod agent_review;
mod agent_tasks;
mod answered;
mod api;
mod asked_twice;
mod close;
mod code;
mod common;
mod concierge;
mod config;
mod control;
mod conversation;
mod deletion;
mod document_answers;
mod document_reactions;
mod documents;
mod error_codes;
mod glance;
mod groups;
mod item_batches;
mod launch_preview;
mod launch_revision;
mod lifecycle;
mod logbook;
mod machine;
mod messages;
mod mobile;
mod places;
mod points;
mod points_commands;
mod points_sending;
mod points_to_task;
mod private_drafts;
mod proposals;
mod publish;
mod results;
mod review;
mod review_decision;
mod review_guide;
mod roles;
mod runs;
mod settings;
mod several_accounts;
mod sign_in;
mod silence_reminders;
mod stall_alerts;
mod task_attachments;
mod task_concierge;
mod task_routes;
mod team;
mod thread;
mod visit;
