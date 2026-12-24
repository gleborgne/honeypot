//! The message bar under the tabs.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::Shell;
use crate::screens::conversation::{self, WriteTo};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

pub(super) fn message_bar(
    shell: &mut Shell,
    _exec: &ExecutionView,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    // Only live agents can read a message.
    let live: Vec<(usize, String)> = shell
        .cockpit
        .sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| s.live.is_some())
        .map(|(ix, s)| (ix, s.agent.clone()))
        .collect();
    if live.is_empty() {
        // Nobody reads now: say so, instead of a field that cannot send.
        return div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon_colored(AppIcon::Chat, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(tr("ui.calm.message.nobody"))
            .into_any_element();
    }
    // The target is always a live agent.
    if !live.iter().any(|(ix, _)| *ix == shell.cockpit.target) {
        shell.cockpit.target = live[0].0;
    }
    let scroll = shell.cockpit.page_scroll.clone();
    conversation::settle(shell, &WriteTo::Run, Some(&scroll), window, cx);
    let state = &shell.cockpit;
    // Folded, the reader and the field are on the same line.
    let folded = state.message.folded();
    let session = state.target_session();
    let agent = session.map(|s| s.agent.clone()).unwrap_or_default();
    let hint = session.and_then(|s| {
        viewmodel::message_hint(s.live.as_ref(), false, !state.message.images.is_empty())
    });
    let several = live.len() > 1;
    let mut target = div()
        .id("message-target")
        .flex()
        .items_center()
        .gap_1()
        .px(px(10.))
        .h(px(28.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::MEDIUM)
        .child(trf("ui.cockpit.message.to", &[("agent", agent)]));
    if several {
        target = focusable(target)
            .cursor_pointer()
            .role(Role::Button)
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.target_menu = !this.cockpit.target_menu;
                cx.notify();
            }));
    }
    let mut head = div()
        .relative()
        .flex()
        .flex_none()
        .pl_4()
        .when(!folded, |head| head.pr_4().pt_3())
        .child(target);
    if several && state.target_menu {
        let current = state.target;
        let mut menu = div()
            .absolute()
            .bottom(px(32.))
            .left(px(16.))
            .w(px(220.))
            .p_1()
            .flex()
            .flex_col()
            .bg(c(theme::SURFACE))
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .rounded(theme::radius_menu())
            .shadow(theme::shadow_floating());
        for (ix, name) in live {
            let selected = ix == current;
            let mut row = focusable(
                div()
                    .id(("message-target-item", ix))
                    .px_2()
                    .py(px(6.))
                    .rounded(theme::radius_small())
                    .text_size(theme::text_secondary())
                    .cursor_pointer()
                    .role(Role::MenuItem)
                    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                    .child(name),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cockpit.target = ix;
                this.cockpit.message.commands.close();
                this.cockpit.target_menu = false;
                cx.notify();
            }));
            if selected {
                row = row
                    .bg(c(theme::SURFACE_MUTED))
                    .font_weight(FontWeight::SEMIBOLD);
            }
            menu = menu.child(row);
        }
        head = head.child(menu);
    }
    let message = conversation::render(&state.message, "cockpit-message", &WriteTo::Run, hint, cx);
    let bar = div()
        .flex()
        .flex_none()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(head);
    let bar = if folded {
        bar.items_center()
            .child(message.flex_1().min_w_0().border_t_0())
    } else {
        bar.flex_col().child(message)
    };
    state.message.boxed(bar, cx).into_any_element()
}
