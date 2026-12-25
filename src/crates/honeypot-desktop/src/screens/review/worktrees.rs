//! Where the agents worked: open it in the IDE or a terminal.

use gpui_kit::*;

use super::open_in;
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

pub(super) fn cards(shell: &Shell, review: &ReviewView, cx: &mut Context<Shell>) -> Div {
    // On another machine, its folders cannot be opened from here.
    let here = shell.store.is_here(&review.task);
    let trees = review.worktrees.iter().enumerate();
    let cards: Vec<_> = trees.map(|(ix, tree)| one(ix, tree, here, cx)).collect();
    div().flex().flex_col().gap_2().children(cards)
}

/// Name and path on the left, "open in the IDE" and "open a terminal" on the right.
fn one(ix: usize, tree: &Worktree, here: bool, cx: &mut Context<Shell>) -> Div {
    let name = match &tree.branch {
        Some(branch) => format!("{} · {}", tree.repo, branch),
        None => tree.repo.clone(),
    };
    let path = with_tooltip(
        div()
            .id(("review-worktree-path", ix))
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .font_family(theme::mono())
            .truncate()
            .child(tree.path.clone()),
        tree.path.clone().into(),
    );
    let opens = |id: &str, icon, key, terminal| {
        let path = tree.path.clone();
        icon_button(format!("{id}-{ix}"), icon, tr(key), IconBtnKind::Ghost)
            .on_click(cx.listener(move |this, _, _, cx| open_in(this, &path, terminal, cx)))
    };
    let buttons = here.then(|| {
        [
            opens("review-ide", AppIcon::Ide, "ui.review.open_ide", false),
            opens(
                "review-terminal",
                AppIcon::Terminal,
                "ui.review.open_terminal",
                true,
            ),
        ]
    });
    card().p_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::Worktree, ICON, theme::TEXT_SUBTLE))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(name))
                    .child(path),
            )
            .children(buttons.into_iter().flatten()),
    )
}
