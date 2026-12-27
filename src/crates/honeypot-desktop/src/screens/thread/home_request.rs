//! "The request", on the first page of a task: what was asked, its images, its success criteria,
//! its projects. In a column of its own, under the others, or in the band over the conversation.

use gpui_kit::*;

use super::documents::projects;
use super::home_state::Part;
use super::home_status::column_title;
use super::side_rows;
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::{description, prepare};
use honeypot_ui::i18n::tr;
use honeypot_view::board::Row;

/// Widest text: a longer line is tiring to read.
const TEXT: f32 = 760.;

pub(super) fn request(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let title = column_title(tr("ui.thread.request")).into_any_element();
    let text = match shell.store.task(&row.task.id).cloned() {
        Some(card) => description::panel(shell, &card, Some(title), window, cx),
        // A closed task: nothing to write any more.
        None => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(title)
            .child(description::reading(
                shell,
                "closed-description",
                &project_of(&row.task),
                &row.task.id,
                &row.task.description,
                cx,
            ))
            .into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(TEXT))
        .gap(px(18.))
        .child(text)
        .children(criteria(shell, row, window, cx))
        .child(projects(shell, row, cx))
}

/// Folded behind their number. Without one, only the way to add some.
fn criteria(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let known = row.task.success_criteria.iter();
    let count = known.filter(|line| !line.trim().is_empty()).count();
    if count == 0 {
        // The first line is saved while it is being written or dictated: its box stays open then.
        if prepare::writes_criteria(shell) {
            shell.thread.home_mut().open.insert(Part::Criteria);
        }
        return prepare::criteria_section(shell, &row.task, None, window, cx);
    }
    let head = side_rows::fold(
        shell,
        Part::Criteria,
        tr("ui.prepare.criteria"),
        Some(count.to_string().into()),
        cx,
    )
    .font_weight(FontWeight::SEMIBOLD);
    if shell.thread.home().open.contains(&Part::Criteria) {
        let head = Some(head.into_any_element());
        return prepare::criteria_section(shell, &row.task, head, window, cx);
    }
    Some(div().child(head))
}
