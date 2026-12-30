//! Building blocks shared by the agent and orchestration editors: the open file and its
//! problems, the conflict and unsaved-changes banners, the "new" and "delete" dialogs, and the
//! demo states of `--screen`.
//!
//! Icons come from `components/icons.rs`; the "Editor / YAML" switch, the YAML editor and its
//! diagnostics from `view_switch.rs`.

use std::sync::Mutex;

pub use honeypot_ui::view_switch::{ViewMode, view_switch};

mod banners;
mod dialogs;
mod doc;
mod editor_layout;
mod form_controls;
mod labels;
mod problems;

pub use banners::{Pending, conflict_banner, pending_banner, quiet_line};
pub use dialogs::{
    DeleteDialog, NewDialog, NewSource, delete_body, dialog, dialog_header, name_input,
};
pub use doc::{Doc, DocSource, call_soft};
pub use editor_layout::{
    doc_meta, editor_frame, editor_head, list_column, list_row, page_scroller, save_button,
    save_status, saved_note,
};
pub use form_controls::{field, field_error, form_section, pick, text_input};
pub use labels::{harness_health_tag, harness_label, location_label, used_by_row};
pub use problems::{Problem, problem_list, show_squiggles};

// ---------------------------------------------------------------- demo states

static DEMO: Mutex<Option<String>> = Mutex::new(None);

/// The `--screen` name of the mock demo (`agents-conflict`, `orch-invalid`…).
pub fn set_demo(screen: Option<String>) {
    *DEMO.lock().unwrap_or_else(|e| e.into_inner()) = screen;
}

/// The demo state asked for, once: the screen applies it the first time it opens.
pub fn take_demo(prefix: &str) -> Option<String> {
    let mut demo = DEMO.lock().unwrap_or_else(|e| e.into_inner());
    if demo.as_deref().is_some_and(|d| d.starts_with(prefix)) {
        demo.take()
    } else {
        None
    }
}
