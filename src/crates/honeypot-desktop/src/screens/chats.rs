//! Free chat (Chat.dc.html, §9): a conversation with an agent in the project's home folder,
//! outside any task. Text and images; the agent's permission requests are answered here.

use gpui_kit::*;
use honeypot_core::{ChatId, ProjectId, RequestId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::screens::conversation::{self, Composer};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, TagKind};

pub struct ChatsState {
    project: Option<ProjectId>,
    list: Vec<ChatSummary>,
    selected: Option<ChatId>,
    detail: Option<ChatDetail>,
    composer: Composer,
}

impl ChatsState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            project: None,
            list: vec![],
            selected: None,
            detail: None,
            composer: Composer::new(tr("ui.chats.placeholder"), send, window, cx),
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
        let Some(id) = self.selected.clone() else {
            self.detail = None;
            return;
        };
        let result = store.client.chat(&id);
        // While the cache loads a newly selected chat, keep showing nothing rather than another.
        match store.keep(result) {
            Some(detail) => self.detail = Some(detail),
            None if self.detail.as_ref().map(|d| &d.summary.id) != Some(&id) => self.detail = None,
            None => {}
        }
    }
}

fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.chats.composer
}

fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(chat) = shell.chats.selected.clone() else {
        return;
    };
    let Some(message) = shell.chats.composer.message(cx) else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| client.send_chat(&chat, message),
        |shell, _, window, cx| shell.chats.composer.clear(window, cx),
    );
}

fn answer(
    shell: &mut Shell,
    request: RequestId,
    allow: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(chat) = shell.chats.selected.clone() else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| client.answer_chat(&chat, &request, allow),
        |_, _, _, _| {},
    );
}

fn title(summary: &ChatSummary) -> String {
    if summary.title.trim().is_empty() {
        tr("ui.chats.untitled").to_string()
    } else {
        summary.title.clone()
    }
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
            |this, _, window, cx| {
                let Some(project) = this.chats.project.clone() else {
                    return;
                };
                this.call(
                    window,
                    cx,
                    move |client| client.create_chat(&project),
                    |shell, id, _, _| shell.chats.selected = Some(id),
                );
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
                    .child(title(chat)),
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

    let messages = viewmodel::chat_messages(&detail.entries);
    let busy = detail.live.is_some_and(|l| l.busy);
    let mut bubbles = conversation::bubbles(&messages, busy, "chat-messages", answer, cx);
    if let Some(file) = &detail.writing {
        bubbles = bubbles.child(muted(trf("ui.chats.writing", &[("file", file.clone())])));
    }
    let hint = viewmodel::message_hint(detail.live.as_ref(), true, !st.composer.images.is_empty());
    let composer = conversation::render(&st.composer, "chat", composer, send, hint, cx);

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
    if !detail.changed.is_empty() {
        files = files.child(div().mt_2().child(section_label(tr("ui.chats.changed"))));
    }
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

    let mut header = div()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title(&detail.summary)),
        )
        .child(muted(detail.summary.agent.clone()));
    if detail.live.is_none() && !detail.entries.is_empty() {
        header = header.child(muted(tr("ui.chats.stopped")));
    }
    let center = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(header)
        .child(bubbles)
        .child(composer);
    div()
        .size_full()
        .flex()
        .child(list)
        .child(center)
        .child(files)
        .into_any_element()
}
