//! What stands around the conversation, on the right: the home folder, the files changed by the
//! chat, the permissions of its agent.

use gpui_kit::*;

use super::ChatsState;
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::chat_layout::DETAILS_WIDTH;
use honeypot_view::viewmodel::{self, TagKind};

/// The short name of a permission profile (`writes in its folder`).
fn profile_key(profile: PermissionProfile) -> &'static str {
    match profile {
        PermissionProfile::ReadOnly => "ui.settings.perm.read_only",
        PermissionProfile::ReadPlusTools => "ui.settings.perm.read_plus_tools",
        PermissionProfile::WriteWorktree => "ui.settings.perm.write_worktree",
        PermissionProfile::WriteHome => "ui.settings.perm.write_home",
    }
}

/// The right panel: home folder, files changed by the chat, permissions of its agent.
pub(super) fn side_panel(
    st: &ChatsState,
    detail: &ChatDetail,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let block = || div().flex().flex_col().gap_1p5();
    let heading = |name: AppIcon, text: SharedString| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon_colored(name, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(text)
    };

    // The home folder path, then "open the folder", "open a terminal" and "copy the path".
    let (reveal_path, term_path, copy_path) = (
        detail.home.clone(),
        detail.home.clone(),
        detail.home.clone(),
    );
    let home = block()
        .child(heading(AppIcon::Home, tr("ui.chats.home_title")))
        .child(muted(tr("ui.chats.home_help")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_0p5()
                .pl_2p5()
                .pr_0p5()
                .py_0p5()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_MUTED))
                .child(with_tooltip(
                    div()
                        .id("chat-home-path")
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::mono())
                        .text_size(theme::text_meta())
                        .child(viewmodel::display_path(
                            &detail.home,
                            viewmodel::user_home().as_deref(),
                        )),
                    detail.home.clone().into(),
                ))
                .child(
                    icon_button(
                        "chat-home-reveal",
                        AppIcon::FolderOpen,
                        tr("ui.icons.reveal_folder"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        crate::screens::review::open_in(this, &reveal_path, false, cx)
                    })),
                )
                .child(
                    icon_button(
                        "chat-home-terminal",
                        AppIcon::Terminal,
                        tr("ui.icons.open_terminal"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        crate::screens::review::open_in(this, &term_path, true, cx)
                    })),
                )
                .child(
                    icon_button(
                        "chat-home-copy",
                        AppIcon::Copy,
                        tr("ui.icons.copy_path"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_path.clone()));
                    })),
                ),
        );

    let mut changed = block().child(heading(AppIcon::Diff, tr("ui.chats.changed_title")));
    if detail.changed.is_empty() {
        changed = changed.child(muted(tr("ui.chats.changed_none")));
    }
    for (name, change) in &detail.changed {
        let (key, kind, mark) = match change {
            FileChange::Created => ("ui.chats.created", TagKind::Ok, AppIcon::FileNew),
            FileChange::Modified => ("ui.chats.modified", TagKind::Run, AppIcon::FileWrite),
        };
        changed = changed.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_2()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE))
                .child(icon_colored(mark, ICON_SMALL, theme::TEXT_SUBTLE))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .font_family(theme::mono())
                        .text_size(theme::text_meta())
                        .child(name.clone()),
                )
                .child(tag(tr(key), kind)),
        );
    }

    let agent = detail.summary.agent_def.clone();
    let profile = st
        .agent_settings
        .iter()
        .find(|a| a.name == agent)
        .map(|a| a.permissions)
        // The default `chat` agent works in the home folder (§9).
        .or((agent == viewmodel::CHAT_AGENT).then_some(PermissionProfile::WriteHome));
    let perm_title = trf("ui.chats.perm_title", &[("agent", agent.clone())]);
    let (summary, mut lines): (SharedString, Vec<SharedString>) = match profile {
        Some(profile) => (
            tr(profile_key(profile)),
            viewmodel::permission_lines(profile)
                .iter()
                .map(|key| tr(key))
                .collect(),
        ),
        None => {
            let unknown = trf("ui.chats.perm_unknown", &[("agent", agent)]);
            (unknown.clone(), vec![unknown])
        }
    };
    lines.insert(0, perm_title.clone());
    let shield = with_tooltip_lines(
        div()
            .id("chat-perm-shield")
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon_colored(
                AppIcon::Shield,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .child(perm_title),
        lines,
    );
    let mut permissions = block().child(shield).child(
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(summary),
    );
    permissions = permissions.child(
        focusable(div().id("chat-perm-settings"))
            .role(Role::Link)
            .aria_label(tr("ui.chats.perm_change"))
            .rounded(theme::radius_tiny())
            .text_size(theme::text_secondary())
            .text_color(c(theme::LINK))
            .cursor_pointer()
            .hover(|s| s.text_color(c(theme::LINK_HOVER)))
            .on_click(
                cx.listener(|this, _, window, cx| this.go(crate::app::Route::Settings, window, cx)),
            )
            .child(tr("ui.chats.perm_change")),
    );

    div()
        .id("chat-files")
        .flex()
        .flex_col()
        .gap_5()
        .w(px(DETAILS_WIDTH))
        .flex_none()
        .p_5()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll()
        .child(home)
        .child(changed)
        .child(permissions)
        .into_any_element()
}
