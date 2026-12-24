//! What the screens show, worked out without drawing anything: rows, sentences, icons and
//! colors, from the data of `honeypot-client`. No GPUI here, so everything is unit-tested and
//! compiles fast.

pub mod appearance;
pub mod board;
pub mod board_top;
pub mod branches;
pub mod catalog_draft;
pub mod chat_layout;
pub mod concierge;
pub mod dropped_folder;
pub mod engine_choice;
pub mod explorer;
pub mod hover_card;
pub mod markdown_edit;
pub mod markdown_file;
pub mod namesakes;
pub mod neighbour;
pub mod own_commands;
pub mod palette;
pub mod project_picker;
pub mod project_tree;
pub mod request_summary;
pub mod review_comments;
pub mod row_actions;
pub mod safety_mode;
pub mod source;
pub mod style;
pub mod tabs;
pub mod task_mark;
pub mod task_preview;
pub mod text_search;
pub mod theme;
pub mod theme_file;
pub mod theme_library;
pub mod thread;
pub mod viewmodel;
