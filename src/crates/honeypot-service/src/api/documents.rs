//! Documents of a task and the notes of its agents (spec §8).
//!
//! The service is the [`DocumentHost`] of the engine: it stores the versions, journals who did
//! what, and enforces who may rewrite a text or change an item. The human goes through the HTTP
//! routes, with the same storage and fewer rules.
//!
//! The human may also edit `documents/<name>.md` with any editor: a file that no longer matches
//! the last version becomes a new version, by the human.

#[cfg(doc)]
use honeypot_engine::DocumentHost;

mod host;
mod routes;
mod rules;
mod store;
mod views;

use host::with_documents;
pub(crate) use host::{install, part, text, versions};
pub use routes::{BODY_LIMIT, comment, get, list, notes, put, set_item};
use rules::{
    check_content, check_rewrite, check_status, clean, document, is_live, is_same, item, line_of,
    may_decide, name_of, normalized, refused, stale,
};
use store::{adopt_edits, as_published, same_text, store_version, text_of};
pub use views::{ActorView, DocumentDetail, DocumentView};
use views::{Names, detail};
