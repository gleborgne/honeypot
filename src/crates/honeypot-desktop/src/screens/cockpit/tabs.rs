//! The tabs panel, the frame of its long lists, and the chat tab.

use gpui_kit::*;

use super::activity_tab::activity_tab;
use super::artifacts_tab::artifacts_tab;
use super::diff_tab::diff_tab;
use super::log_tab::log_tab;
use super::{Tab, answer_permission};
use crate::app::Shell;
use crate::screens::conversation::{self, WriteTo};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layout::{self};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

// ---------------------------------------------------------------- tabs

pub(super) fn tabs_panel(
    shell: &mut Shell,
    exec: &ExecutionView,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let current = shell.cockpit.tab;
    let tab_button = |tab: Tab, id: &'static str, key: &'static str, cx: &mut Context<Shell>| {
        self::tab(id, tr(key), current == tab).on_click(cx.listener(move |this, _, _, cx| {
            this.cockpit.tab = tab;
            cx.notify();
        }))
    };
    // Description first: what the task is about, then what it did. A dot marks a draft.
    let dirty = crate::screens::description::is_dirty(shell, &exec.task, cx);
    let mut description_tab = self::tab(
        "tab-description",
        tr("ui.cockpit.tab.description"),
        current == Tab::Description,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.cockpit.tab = Tab::Description;
        cx.notify();
    }));
    if dirty {
        description_tab = description_tab
            .aria_label(tr("ui.description.tab_unsaved"))
            .child(
                div()
                    .ml_1p5()
                    .child(crate::screens::description::unsaved_dot()),
            );
    }
    let mut tabs = div()
        .flex()
        .flex_none()
        .px_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(description_tab)
        .child(tab_button(
            Tab::Activity,
            "tab-activity",
            "ui.calm.tab.activity",
            cx,
        ))
        .child(tab_button(Tab::Log, "tab-log", "ui.calm.tab.raw_log", cx))
        .child(tab_button(Tab::Diff, "tab-diff", "ui.cockpit.tab.diff", cx))
        .child(tab_button(
            Tab::Artifacts,
            "tab-artifacts",
            "ui.cockpit.tab.artifacts",
            cx,
        ));
    if let Some(agent) = shell.cockpit.chat_agent.clone() {
        tabs = tabs.child(
            self::tab(
                "tab-chat",
                trf("ui.cockpit.tab.chat", &[("agent", agent)]),
                current == Tab::Chat,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.cockpit.tab = Tab::Chat;
                cx.notify();
            })),
        );
    }
    let content = match current {
        Tab::Description => match shell.store.board_task(&exec.task).cloned() {
            Some(card) => div()
                .px_5()
                .py_4()
                .child(
                    div()
                        .max_w(px(760.))
                        .child(crate::screens::description::panel(
                            shell, &card, None, window, cx,
                        )),
                )
                .into_any_element(),
            None => div().into_any_element(),
        },
        Tab::Activity => activity_tab(shell, exec, cx).into_any_element(),
        // Long lists draw only their visible lines: they keep a height and their own scroll.
        Tab::Log => list_frame(window)
            .child(log_tab(shell, cx))
            .into_any_element(),
        Tab::Diff if shell.cockpit.diff_lines.is_empty() => {
            empty_state(tr(if shell.cockpit.diff_gone {
                "ui.diff.gone"
            } else {
                "ui.diff.empty"
            }))
            .into_any_element()
        }
        Tab::Diff => list_frame(window)
            .child(diff_tab(shell, exec, cx))
            .into_any_element(),
        Tab::Artifacts => artifacts_tab(shell, exec, cx).into_any_element(),
        Tab::Chat => chat_tab(shell, cx).into_any_element(),
    };
    let shows = std::mem::discriminant(&current);
    // As tall as its content, and at least the rest of the page.
    div()
        .flex_auto()
        .flex_shrink_0()
        .min_h(px(240.))
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .child(tabs)
        .child((shell.veils).turning("cockpit-shows", shows, theme::SURFACE, content))
}

/// The box of a long list (log, diff) inside the page: most of the window height.
fn list_frame(window: &Window) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .h(px((layout::viewport_height(window) * 0.6).max(280.)))
}

fn chat_tab(shell: &mut Shell, cx: &mut Context<Shell>) -> impl IntoElement {
    let (Some(transcript), Some(exec)) = (
        shell.cockpit.transcript.as_deref(),
        shell.cockpit.exec.as_ref(),
    ) else {
        return empty_state(tr("ui.chats.empty")).into_any_element();
    };
    let messages = viewmodel::chat_messages(&transcript.entries);
    let busy = transcript.live.is_some_and(|l| l.busy);
    let source = AttachmentSource::Execution(exec.id.clone());
    // The box may write to another agent than the one shown.
    let here = super::message_reader(shell).is_some_and(|to| to.agent == transcript.agent);
    let going = if here {
        conversation::going_bubbles(shell, &WriteTo::Run, cx)
    } else {
        Vec::new()
    };
    conversation::bubbles(
        &messages,
        going,
        busy,
        "agent-chat",
        &source,
        &shell.open_side().thumbs,
        answer_permission,
        cx,
    )
    // As tall as the conversation: the page scrolls.
    .flex_auto()
    .into_any_element()
}
