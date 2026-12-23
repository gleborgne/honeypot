//! The title of a group of tasks, which folds it: the same on the Board and in the list.

use gpui_kit::*;

use crate::app::Shell;
use crate::prefs;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Group;

/// The color of a group: the dot and the progress of its tasks.
pub fn group_color(group: Group) -> u32 {
    match group {
        Group::YourTurn => theme::ACCENT,
        Group::Moving => theme::RUNNING,
        Group::Waiting => theme::TEXT_SUBTLE,
        Group::Later | Group::Closed => theme::BORDER_STRONG,
        Group::DoneToday | Group::DoneEarlier => theme::SUCCESS,
    }
}

/// "Your turn 3": a click folds or unfolds the group. Folded, the count of what waits for the
/// human turns amber, so that it is not forgotten.
pub fn group_heading(group: Group, count: usize, cx: &mut Context<Shell>) -> Stateful<Div> {
    let open = prefs::group_open(group);
    let title = tr(group.title_key());
    let number = div().flex_none().child(count.to_string());
    let number = if group == Group::YourTurn && !open {
        number
            .px(px(8.))
            .rounded_full()
            .bg(c(theme::ACCENT))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        number.text_color(c(theme::TEXT_SUBTLE))
    };
    focusable(
        div()
            .id(SharedString::from(format!("group-{group:?}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .pr_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{title} {count}"))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |_, _, _, cx| {
                prefs::set_group_open(group, !open);
                cx.notify();
            })),
    )
    .child(icon_colored(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
        theme::TEXT_SUBTLE,
    ))
    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
    .child(number)
}
