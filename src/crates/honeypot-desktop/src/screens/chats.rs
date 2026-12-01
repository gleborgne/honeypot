//! Free chat (Chat.dc.html): a conversation with an agent, outside any task. Basic version.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{ChatId, ProjectId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, TagKind};

/// Agent of a new chat. The real list comes from the project settings once the API lands.
const DEFAULT_AGENT: &str = "claude · sonnet";

pub struct ChatsState {
    project: Option<ProjectId>,
    list: Vec<ChatSummary>,
    selected: Option<ChatId>,
    detail: Option<ChatDetail>,
    input: Entity<InputState>,
}

impl ChatsState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.chats.placeholder")));
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    send(shell, window, cx);
                }
            },
        )
        .detach();
        Self {
            project: None,
            list: vec![],
            selected: None,
            detail: None,
            input,
        }
    }

    pub fn load(
        &mut self,
        project: Option<ProjectId>,
        projects: &[ProjectSummary],
        store: &mut Store,
    ) {
        self.project = project.or_else(|| projects.first().map(|p| p.id.clone()));
        let Some(project) = self.project.clone() else {
            return;
        };
        let result = store.client.chats(&project);
        self.list = store.keep(result).unwrap_or_default();
        if self.selected.is_none()
            || !self
                .list
                .iter()
                .any(|c| Some(&c.id) == self.selected.as_ref())
        {
            self.selected = self.list.first().map(|c| c.id.clone());
        }
        self.reload_detail(store);
    }

    fn reload_detail(&mut self, store: &mut Store) {
        self.detail = self.selected.clone().and_then(|id| {
            let result = store.client.chat(&id);
            store.keep(result)
        });
    }
}

fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(chat) = shell.chats.selected.clone() else {
        return;
    };
    let text = shell.chats.input.read(cx).value().trim().to_string();
    if text.is_empty() {
        return;
    }
    let agent = shell
        .chats
        .detail
        .as_ref()
        .map(|d| d.summary.agent.clone())
        .unwrap_or_else(|| DEFAULT_AGENT.to_owned());
    let result = shell.store.client.send_chat(&chat, &agent, &text);
    if shell.store.keep(result).is_some() {
        shell
            .chats
            .input
            .update(cx, |input, cx| input.set_value("", window, cx));
        shell.chats.reload_detail(&mut shell.store);
    }
    cx.notify();
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.chats;
    let mut list = div()
        .id("chat-list")
        .flex()
        .flex_col()
        .gap_1()
        .w(px(270.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    list = list.child(
        button("new-chat", tr("ui.chats.new"), BtnKind::Secondary).on_click(cx.listener(
            |this, _, _, cx| {
                let Some(project) = this.chats.project.clone() else {
                    return;
                };
                let result = this.store.client.create_chat(&project, DEFAULT_AGENT);
                if let Some(id) = this.store.keep(result) {
                    this.chats.selected = Some(id);
                    let projects = this.store.projects.clone();
                    let project = this.chats.project.clone();
                    this.chats.load(project, &projects, &mut this.store);
                }
                cx.notify();
            },
        )),
    );
    for chat in &st.list {
        let id = chat.id.clone();
        let mut row = div()
            .id(format!("chat-{}", chat.id))
            .flex()
            .flex_col()
            .px_2()
            .py(px(7.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chats.selected = Some(id.clone());
                this.chats.reload_detail(&mut this.store);
                cx.notify();
            }))
            .child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(FontWeight::MEDIUM)
                    .child(chat.title.clone()),
            )
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(format!(
                        "{} · {}",
                        chat.agent,
                        viewmodel::format_age(chat.minutes_ago)
                    )),
            );
        if Some(&chat.id) == st.selected.as_ref() {
            row = row
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER));
        }
        list = list.child(row);
    }

    let Some(detail) = st.detail.as_ref() else {
        return div()
            .size_full()
            .flex()
            .child(list)
            .child(empty_state(tr("ui.chats.empty")))
            .into_any_element();
    };

    let mut messages = div()
        .id("chat-messages")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .overflow_y_scroll();
    for message in &detail.messages {
        messages = messages.child(match message {
            ChatMessage::User(text) => div().flex().justify_end().child(
                div()
                    .max_w(px(560.))
                    .px_3()
                    .py_2()
                    .rounded(theme::radius())
                    .bg(theme::accent_soft())
                    .child(text.clone()),
            ),
            ChatMessage::Agent { text, tools } => {
                let mut bubble = div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .max_w(px(640.))
                    .px_3()
                    .py_2()
                    .rounded(theme::radius())
                    .bg(c(theme::SURFACE))
                    .border_1()
                    .border_color(c(theme::BORDER));
                for paragraph in text {
                    bubble = bubble.child(div().child(paragraph.clone()));
                }
                for tool in tools {
                    bubble = bubble.child(
                        div()
                            .text_size(px(theme::TEXT_META))
                            .font_family(theme::MONO)
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(viewmodel::tool_use_text(tool)),
                    );
                }
                div().flex().child(bubble)
            }
        });
    }
    if let Some(file) = &detail.writing {
        messages = messages.child(muted(trf("ui.chats.writing", &[("file", file.clone())])));
    }

    let mut files = div()
        .id("chat-files")
        .flex()
        .flex_col()
        .gap_2()
        .w(px(250.))
        .flex_none()
        .p_4()
        .border_l_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    files = files.child(section_label(tr("ui.chats.home"))).child(
        div()
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_META))
            .child(detail.home.clone()),
    );
    files = files.child(div().mt_2().child(section_label(tr("ui.chats.changed"))));
    for (name, change) in &detail.changed {
        let (key, kind) = match change {
            FileChange::Created => ("ui.chats.created", TagKind::Ok),
            FileChange::Modified => ("ui.chats.modified", TagKind::Run),
        };
        files = files.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(tag(tr(key), kind))
                .child(
                    div()
                        .font_family(theme::MONO)
                        .text_size(px(theme::TEXT_META))
                        .child(name.clone()),
                ),
        );
    }

    let center = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .px_5()
                .py_3()
                .border_b_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(detail.summary.title.clone()),
                )
                .child(muted(detail.summary.agent.clone())),
        )
        .child(messages)
        .child(
            div()
                .flex()
                .gap_2()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .child(div().flex_1().child(Input::new(&st.input)))
                .child(
                    button("chat-send", tr("ui.chats.send"), BtnKind::Primary)
                        .on_click(cx.listener(|this, _, window, cx| send(this, window, cx))),
                ),
        );
    div()
        .size_full()
        .flex()
        .child(list)
        .child(center)
        .child(files)
        .into_any_element()
}
