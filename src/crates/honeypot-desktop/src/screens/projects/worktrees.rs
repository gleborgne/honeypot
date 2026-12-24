//! The worktrees of a task, one line each under it: the branch, who works there, its folder.

use gpui_kit::*;

use super::lines::indented;
use super::tasks::STATUS;
use crate::app::Shell;
use crate::screens::lifecycle;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::project_tree::WorktreeLine;

const HEIGHT: f32 = 30.;

pub(super) fn row(depth: usize, line: WorktreeLine, cx: &mut Context<Shell>) -> Div {
    let tree = line.worktree;
    let key = format!("{}-{}-{}", line.owner.key(), line.task, line.place);
    let small = |text: String| {
        div()
            .min_w_0()
            .truncate()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text)
    };
    let name = match &tree.name {
        Some(name) => name.clone().into(),
        None => tr("ui.tree.worktree.run"),
    };
    let agents = tree.agent_titles();
    let at_work = !agents.is_empty();
    let path = tree.path.clone();
    let folder = icon_button(
        SharedString::from(format!("worktree-folder-{key}")),
        AppIcon::FolderOpen,
        tr("ui.cockpit.workdir_open"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        lifecycle::open_result(this, crate::editor::open_folder(&path));
        cx.notify();
    }));
    let task = line.task.clone();
    let band = focusable(
        div()
            .id(SharedString::from(format!("worktree-{key}")))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .min_h(px(HEIGHT))
            .pl(px(28.))
            .pr_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&task, window, cx))),
    )
    .child(div().flex_none().child(icon_colored(
        AppIcon::Branch,
        ICON_SMALL,
        if at_work {
            theme::RUNNING
        } else {
            theme::TEXT_SUBTLE
        },
    )))
    .child(
        div()
            .flex_none()
            .max_w(relative(0.3))
            .truncate()
            .text_size(theme::text_secondary())
            .child(name),
    )
    .children(
        tree.branch
            .clone()
            .map(|branch| small(branch).font_family(theme::mono())),
    )
    .child(small(tree.repo.clone()).flex_none())
    .child(div().flex_1())
    .children(at_work.then(|| {
        div()
            .flex()
            .flex_none()
            .max_w(relative(0.35))
            .items_center()
            .gap_1p5()
            .child(icon(AppIcon::Agent, ICON_SMALL))
            .child(small(agents.join(", ")))
    }))
    .child(folder);
    indented(depth)
        .child(div().flex_none().w(px(STATUS)))
        .child(band)
}
