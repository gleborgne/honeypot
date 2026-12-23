//! The name of a group, written in its place in the tree. Enter keeps it, Esc drops it.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use honeypot_core::GroupId;

use super::lines::indented;
use super::{Naming, fold, say, shown};
use crate::app::Shell;
use crate::screens::project_form::set_text;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_tree::Node;

/// A new group in `parent`. The search and the filter would hide it: they go.
pub(super) fn start_new(
    shell: &mut Shell,
    parent: Option<GroupId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(parent) = &parent {
        fold(Node::Group(parent.clone()).key(), true, cx);
    }
    shell.tree.running_only = false;
    set_text(&shell.tree.search, "", window, cx);
    write(shell, Naming::New { parent }, String::new(), window, cx);
}

pub(super) fn rename(shell: &mut Shell, id: GroupId, window: &mut Window, cx: &mut Context<Shell>) {
    let name = shell.store.tree.name(&id).unwrap_or_default().to_owned();
    write(shell, Naming::Rename(id), name, window, cx);
}

fn write(
    shell: &mut Shell,
    naming: Naming,
    name: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.tree;
    st.naming = Some(naming);
    st.notice = None;
    st.show.set(true);
    set_text(&st.name, name, window, cx);
    st.name.update(cx, |i, cx| i.focus(window, cx));
    cx.notify();
}

/// An empty name is a change of mind.
pub(super) fn keep(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let name = shell.tree.name.read(cx).value().trim().to_owned();
    let naming = shell.tree.naming.take();
    cx.notify();
    if name.is_empty() {
        return;
    }
    match naming {
        Some(Naming::New { parent }) => {
            let sent = name.clone();
            shell.call(
                window,
                cx,
                move |client| client.create_group(&sent, parent.as_ref(), &[]),
                move |shell, _, window, cx| {
                    let text = trf("ui.tree.said.created", &[("name", name)]);
                    say(shell, text, None, window, cx);
                },
            );
        }
        Some(Naming::Rename(id)) if shell.store.tree.name(&id) != Some(name.as_str()) => {
            shell.call(
                window,
                cx,
                move |client| client.rename_group(&id, &name),
                |_, (), _, _| {},
            );
        }
        _ => {}
    }
}

pub(super) fn row(shell: &Shell, depth: usize, cx: &mut Context<Shell>) -> Div {
    let row = indented(depth)
        .min_h(px(46.))
        .gap_2()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::GROUP_BG))
        .child(div().flex_none().w(px(ICON)))
        .child(div().flex_none().child(icon_colored(
            AppIcon::Folder,
            17.,
            theme::TEXT_STRONG_MUTED,
        )))
        .child(
            div().w(px(280.)).child(
                Input::new(&shell.tree.name)
                    .aria_label(tr("ui.tree.name.placeholder"))
                    .min_h(px(34.)),
            ),
        )
        .child(
            square_button(
                "tree-name-keep",
                AppIcon::Check,
                vec![tr("ui.tree.name.keep")],
                SquareKind::Primary,
            )
            .size(px(34.))
            .on_click(cx.listener(|this, _, window, cx| keep(this, window, cx))),
        )
        .child(
            square_button(
                "tree-name-cancel",
                AppIcon::Close,
                vec![tr("ui.tree.name.cancel")],
                SquareKind::Ghost,
            )
            .size(px(34.))
            .on_click(cx.listener(|this, _, _, cx| {
                this.tree.naming = None;
                cx.notify();
            })),
        );
    shown(shell, row)
}
