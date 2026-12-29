//! `--screen project-sheet…` (mock): the sheet of a project over the Board, on one of its pages.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::{memory, open, repeat_form, turn_to};
use crate::app::Shell;
use honeypot_view::project_sheet::Page;

/// The start of the names of these screens.
pub(super) const NAME: &str = "project-sheet";

/// `project-sheet`, `project-sheet-<page>`, `project-sheet-empty[-<page>]` (a project with
/// nothing yet), `project-sheet-new-repeat`, `project-sheet-new-fact`.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(rest) = name.strip_prefix(NAME) else {
        return;
    };
    let rest = rest.trim_start_matches('-');
    let (project, rest) = match rest.strip_prefix("empty") {
        Some(rest) => ("docs-site", rest.trim_start_matches('-')),
        None => ("honeypot", rest),
    };
    open(shell, ProjectId::from(project), window, cx);
    match rest {
        "new-repeat" => {
            turn_to(shell, Page::Planned, cx);
            repeat_form::start(shell, None, window, cx);
        }
        "new-fact" => {
            turn_to(shell, Page::Memory, cx);
            memory::write(shell, memory::Of::New, String::new(), window, cx);
        }
        page => {
            if let Some(page) = Page::from_name(page) {
                turn_to(shell, page, cx);
            }
        }
    }
}
