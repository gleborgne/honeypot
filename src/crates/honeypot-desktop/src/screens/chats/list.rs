//! The chats of the project, and the way to start a new one.

use gpui_kit::*;

use super::{deletion, new_chat, title};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::chat_layout::LIST_WIDTH;
use honeypot_view::viewmodel;

/// `filter`: the choice of the project.
pub(super) fn list(shell: &Shell, filter: Div, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.chats;
    let mut list = div()
        .id("chat-list")
        .flex()
        .flex_col()
        .gap_1()
        .w(px(LIST_WIDTH))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll()
        .child(div().pb_1().child(filter));
    if let Some(project) = &st.project {
        let project = project.as_str().to_owned();
        list = list.child(with_tooltip(
            div()
                .id("chat-list-project")
                .flex()
                .items_center()
                .gap_1p5()
                .px_1()
                .pb_1()
                .min_w_0()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon_colored(
                    AppIcon::Worktree,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(div().flex_1().min_w_0().truncate().child(trf(
                    "ui.chats.list_project",
                    &[("project", project.clone())],
                ))),
            trf("ui.chats.list_project_help", &[("project", project)]),
        ));
    }
    list = list.child(
        button_with_icon(
            "new-chat",
            AppIcon::Plus,
            tr("ui.chats.new"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| new_chat::start(this, window, cx))),
    );
    for chat in &st.list {
        let id = chat.id.clone();
        let hover = SharedString::from(format!("chat-line-{}", chat.id));
        let bin = deletion::bin(format!("chat-delete-{}", chat.id), chat, cx)
            .absolute()
            .top(px(4.))
            .right(px(4.))
            .bg(c(theme::SURFACE))
            .opacity(0.)
            .group_hover(hover.clone(), |s| s.opacity(1.))
            .focus_visible(|s| theme::focus_ring(s).opacity(1.));
        let selected = Some(&chat.id) == st.selected.as_ref();
        let mut row = focusable(div().id(format!("chat-{}", chat.id)))
            .role(Role::Button)
            .aria_label(title(chat).to_string())
            // Always there, so that the words do not move when the row is chosen.
            .border_1()
            .border_color(transparent_black())
            .group(hover)
            .relative()
            .flex()
            .flex_col()
            .px_2()
            .py(px(7.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chats.selected = Some(id.clone());
                this.chats.drawer = None;
                this.chats.composer.commands.close();
                this.chats.reload_detail(&mut this.store);
                cx.notify();
            }))
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(theme::text_secondary())
                    .font_weight(FontWeight::MEDIUM)
                    .child(title(chat)),
            )
            .child(
                div()
                    .truncate()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(format!(
                        "{} · {}",
                        chat.agent,
                        viewmodel::format_age(chat.minutes_ago)
                    )),
            );
        if selected {
            row = row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER));
        }
        list = list.child(row.child(bin));
    }
    list.into_any_element()
}
