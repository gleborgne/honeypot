//! The top of a conversation: its title, `harness · model`, its state and its actions. When a
//! panel has no room beside the conversation, the button that opens it is here.

use gpui_kit::*;

use super::{ChatsState, Drawer, deletion, stop_chat, task_from_chat, title};
use crate::app::Shell;
use crate::screens::account_choice::{self, Work};
use crate::screens::pickers::Menu;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::chat_layout::ChatLayout;
use honeypot_view::thread::session;
use honeypot_view::viewmodel;

/// Below this width the title has a line of its own.
const ONE_LINE: f32 = 800.;

/// `width`: the room of the conversation.
pub(super) fn heading(
    shell: &Shell,
    detail: &ChatDetail,
    layout: ChatLayout,
    width: f32,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let st = &shell.chats;
    let started = !detail.entries.is_empty() || detail.live.is_some();
    let (state_key, state_kind) = viewmodel::chat_state(detail.live.as_ref(), started);
    let engine = match &detail.conversation.effort {
        Some(effort) => format!(
            "{} · {}",
            detail.summary.agent,
            session::effort_line(effort)
        ),
        None => detail.summary.agent.clone(),
    };
    let mut actions = div().flex().flex_none().items_center().gap_1();
    if !layout.details {
        actions = actions.child(with_tooltip(
            button_with_icon(
                "chat-details",
                AppIcon::PanelDetails,
                tr("ui.chats.details"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|this, _, _, cx| open(this, Drawer::Details, cx))),
            tr("ui.chats.details_help"),
        ));
    }
    actions = actions.child(
        icon_button(
            "chat-to-task",
            AppIcon::ToTask,
            tr("ui.icons.to_task"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| task_from_chat(this, window, cx))),
    );
    if detail.live.is_some() {
        actions = actions.child(
            icon_button(
                "chat-stop",
                AppIcon::Stop,
                tr("ui.icons.stop_chat"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(|this, _, window, cx| stop_chat(this, window, cx))),
        );
    }

    actions = actions.child(deletion::bin("chat-delete", &detail.summary, cx));

    let full = SharedString::from(title(&detail.summary));
    // Two lines at most; the pointer over it, or a screen reader, gives the whole title.
    let name = with_tooltip(
        div()
            .id("chat-title")
            .min_w_0()
            .flex_1()
            .font_family(theme::display())
            .text_size(theme::text_headline())
            .line_height(relative(1.4))
            .font_weight(FontWeight::SEMIBOLD)
            .line_clamp(2)
            .text_ellipsis()
            .role(Role::Heading)
            .aria_label(full.clone())
            .child(full.clone()),
        full,
    );
    let about = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_none()
                .px_2p5()
                .py(px(2.))
                .rounded_full()
                .bg(c(theme::SURFACE_MUTED))
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(engine),
        )
        .children(account(shell, detail, cx))
        .child(tag(tr(state_key), state_kind));
    let row = div().w_full().flex().items_center().gap_3();
    let mut header = div()
        .w_full()
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
        .px_6()
        .py_3p5()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .children((!layout.list).then(|| picker(st, cx)));
    header = if width < ONE_LINE {
        header
            .child(row.child(name).child(actions))
            .child(div().flex().child(about))
    } else {
        header.child(row.child(name).child(about).child(actions))
    };
    if detail.live.is_none() && started {
        header = header.child(muted(tr("ui.chats.stopped")));
    }
    header.into_any_element()
}

/// Which account works, where the harness has several.
fn account(shell: &Shell, detail: &ChatDetail, cx: &mut Context<Shell>) -> Option<Div> {
    let quota = detail.conversation.quota.as_deref()?;
    let work = Work::Chat(detail.summary.id.clone());
    account_choice::picker(shell, Menu::ChatAccount, quota, work, cx)
}

/// The button that takes the place of the list of the chats: the project and how many it has.
fn picker(st: &ChatsState, cx: &mut Context<Shell>) -> Div {
    let count = trn("ui.chats.picker", st.list.len());
    let label = match &st.project {
        Some(project) => format!("{project} · {count}").into(),
        None => count,
    };
    div().flex().pb_1().child(with_tooltip(
        button_with_icon("chat-picker", AppIcon::Chat, label, BtnKind::Secondary)
            .child(icon(AppIcon::ChevronDown, ICON_SMALL))
            .on_click(cx.listener(|this, _, _, cx| open(this, Drawer::List, cx))),
        tr("ui.chats.picker_help"),
    ))
}

fn open(shell: &mut Shell, drawer: Drawer, cx: &mut Context<Shell>) {
    shell.chats.drawer = Some(drawer);
    cx.notify();
}
