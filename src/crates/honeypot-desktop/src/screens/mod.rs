//! One module per screen. Each owns its state struct (held by the `Shell`) and a `render`.

pub mod agents;
pub mod catalog_kit;
pub mod chats;
pub mod close_task;
pub mod cockpit;
pub mod config;
pub mod conversation;
pub mod description;
pub mod diff_split;
pub mod global_settings;
pub mod home;
pub mod inbox;
pub mod inbox_context;
pub mod kanban;
pub mod launch;
pub mod lifecycle;
pub mod new_task;
pub mod onboarding;
pub mod orchestrations;
pub mod project_form;
pub mod project_learned;
pub mod remove_project;
pub mod review;
pub mod settings;
pub mod tasks;
pub mod workstreams;
