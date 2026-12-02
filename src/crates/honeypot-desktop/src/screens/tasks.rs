//! The Tasks section (DESIGN.md "Navigation"): one entry, two views of the same tasks. The list
//! with the task screen (`cockpit.rs`, route `Cockpit`) and the kanban (`kanban.rs`). Both draw
//! the [`view_toggle`] of this module.

use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::components::AppIcon;
use crate::i18n::tr;
use crate::view_switch;

/// A view of the Tasks section.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TasksView {
    List,
    Kanban,
}

impl TasksView {
    fn route(self) -> Route {
        match self {
            Self::List => Route::Cockpit,
            Self::Kanban => Route::Kanban,
        }
    }
}

/// The "List / Kanban" switch.
pub fn view_toggle(current: TasksView, cx: &mut Context<Shell>) -> Div {
    view_switch::segmented(
        "tasks-view",
        current,
        &[
            (TasksView::List, AppIcon::NavList, tr("ui.tasks.view.list")),
            (
                TasksView::Kanban,
                AppIcon::NavKanban,
                tr("ui.tasks.view.kanban"),
            ),
        ],
        cx,
        |this: &mut Shell, view, window, cx| this.go(view.route(), window, cx),
    )
}
