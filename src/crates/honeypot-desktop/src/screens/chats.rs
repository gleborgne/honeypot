//! Free chat (Chat.dc.html, §9): a conversation with an agent in the project's home folder,
//! outside any task. Text and images; the agent's permission requests are answered here.

use gpui_kit::component::input::{Input, InputState};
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
    /// Agents of the project (the root folder's `chat` agent is the default one).
    agents: Vec<String>,
    /// The "new chat" panel: agent (`None` = default), harness (`None` = the agent's) and model.
    form_open: bool,
    form_agent: Option<String>,
    form_harness: Option<String>,
    form_model: Entity<InputState>,
}

impl ChatsState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            project: None,
            list: vec![],
            selected: None,
            detail: None,
            composer: Composer::new(tr("ui.chats.placeholder"), send, window, cx),
            agents: vec![],
            form_open: false,
            form_agent: None,
            form_harness: None,
            form_model: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("ui.chats.new_model_placeholder"))
            }),
        }
    }

    fn has_chat_agent(&self) -> bool {
        self.agents.iter().any(|a| a == viewmodel::CHAT_AGENT)
    }

    /// Opens or closes the "new chat" panel. Without a `chat` agent the harness must be chosen:
    /// the first one is preselected.
    fn toggle_form(&mut self, harnesses: &[String]) {
        self.form_open = !self.form_open;
        if self.form_open {
            self.form_agent = None;
            self.form_harness = if self.has_chat_agent() {
                None
            } else {
                harnesses.first().cloned()
            };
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
        let result = store.client.project_settings(&project);
        if let Some(settings) = store.keep(result) {
            self.agents = settings.agents.into_iter().map(|a| a.name).collect();
        }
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

/// The panel of a new chat: agent, harness and model (§9: fixed at creation).
fn new_chat_form(
    st: &ChatsState,
    usage: &[HarnessUsage],
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let harnesses = viewmodel::chat_harnesses(usage);
    let has_chat_agent = st.has_chat_agent();

    let mut agents = div().flex().flex_wrap().gap_1p5().child(
        choice(
            "nc-agent-default",
            tr("ui.chats.new_agent_default"),
            st.form_agent.is_none(),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.chats.form_agent = None;
            cx.notify();
        })),
    );
    for name in &st.agents {
        let pick = name.clone();
        agents = agents.child(
            choice(
                format!("nc-agent-{name}"),
                name.clone(),
                st.form_agent.as_deref() == Some(name.as_str()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chats.form_agent = Some(pick.clone());
                cx.notify();
            })),
        );
    }

    let mut harness = div().flex().flex_wrap().gap_1p5();
    // Without a `chat` agent there is no harness to take from the agent by default.
    if has_chat_agent || st.form_agent.is_some() {
        harness = harness.child(
            choice(
                "nc-harness-agent",
                tr("ui.chats.new_harness_agent"),
                st.form_harness.is_none(),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.chats.form_harness = None;
                cx.notify();
            })),
        );
    }
    for name in &harnesses {
        let pick = name.clone();
        harness = harness.child(
            choice(
                format!("nc-harness-{name}"),
                name.clone(),
                st.form_harness.as_deref() == Some(name.as_str()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chats.form_harness = Some(pick.clone());
                cx.notify();
            })),
        );
    }

    let field = |label: SharedString, content: AnyElement| {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(section_label(label))
            .child(content)
    };
    let mut panel = card().p_3().gap_3().mb_1();
    if !has_chat_agent {
        panel = panel.child(muted(tr("ui.chats.new_no_agent")));
    }
    panel
        .child(field(tr("ui.chats.new_agent"), agents.into_any_element()))
        .child(field(
            tr("ui.chats.new_harness"),
            harness.into_any_element(),
        ))
        .child(field(
            tr("ui.chats.new_model"),
            Input::new(&st.form_model).into_any_element(),
        ))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button("nc-create", tr("ui.chats.new_create"), BtnKind::Primary)
                        .on_click(cx.listener(|this, _, window, cx| create_chat(this, window, cx))),
                )
                .child(
                    button("nc-cancel", tr("ui.chats.new_cancel"), BtnKind::Ghost).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.chats.form_open = false;
                            cx.notify();
                        }),
                    ),
                ),
        )
}

fn create_chat(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &shell.chats;
    let Some(project) = st.project.clone() else {
        return;
    };
    let request = viewmodel::new_chat(
        st.form_agent.as_deref(),
        st.form_harness.as_deref(),
        &st.form_model.read(cx).value(),
        st.has_chat_agent(),
        &viewmodel::chat_harnesses(&shell.store.counters.harnesses),
    );
    shell.call(
        window,
        cx,
        move |client| client.create_chat(&project, request),
        |shell, id, window, cx| {
            shell.chats.selected = Some(id);
            shell.chats.form_open = false;
            shell
                .chats
                .form_model
                .update(cx, |input, cx| input.set_value("", window, cx));
        },
    );
}

fn stop_chat(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(chat) = shell.chats.selected.clone() else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| client.stop_chat(&chat),
        |_, _, _, _| {},
    );
}

/// Opens the new-task screen with a task drafted from the conversation (§9): the human reads,
/// corrects and saves it there.
fn task_from_chat(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(project), Some(detail)) = (shell.chats.project.clone(), shell.chats.detail.as_ref())
    else {
        return;
    };
    let draft = viewmodel::task_draft(&detail.entries);
    shell.go(crate::app::Route::NewTask, window, cx);
    shell
        .new_task
        .prefill(project, &draft, &shell.store, window, cx);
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
                let harnesses = viewmodel::chat_harnesses(&this.store.counters.harnesses);
                this.chats.toggle_form(&harnesses);
                cx.notify();
            },
        )),
    );
    if st.form_open {
        list = list.child(new_chat_form(st, &shell.store.counters.harnesses, cx));
    }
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
    let source = AttachmentSource::Chat(detail.summary.id.clone());
    let mut bubbles = conversation::bubbles(
        &messages,
        busy,
        "chat-messages",
        &source,
        &shell.store.thumbs,
        answer,
        cx,
    );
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

    let (state_key, state_kind) = viewmodel::chat_state(detail.live.as_ref());
    let mut actions = div().flex().items_center().gap_2();
    if !detail.entries.is_empty() {
        actions = actions.child(
            button("chat-to-task", tr("ui.chats.to_task"), BtnKind::Secondary)
                .on_click(cx.listener(|this, _, window, cx| task_from_chat(this, window, cx))),
        );
    }
    if detail.live.is_some() {
        actions = actions.child(
            button("chat-stop", tr("ui.chats.stop"), BtnKind::Danger)
                .on_click(cx.listener(|this, _, window, cx| stop_chat(this, window, cx))),
        );
    }
    let mut header = div()
        .flex()
        .flex_col()
        .gap_1()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title(&detail.summary)),
                )
                .child(tag(tr(state_key), state_kind))
                .child(actions),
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
