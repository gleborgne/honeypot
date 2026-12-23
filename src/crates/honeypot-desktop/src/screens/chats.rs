//! Free chat (Chat.dc.html, §9): a conversation with an agent in the project's home folder,
//! outside any task. Text and images; the agent's permission requests are answered here.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use honeypot_core::{ChatId, ProjectId, RequestId};

use crate::app::Shell;
use crate::screens::conversation::{self, Composer, WriteTo};
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self, TagKind};

pub struct ChatsState {
    project: Option<ProjectId>,
    list: Vec<ChatSummary>,
    selected: Option<ChatId>,
    detail: Option<ChatDetail>,
    composer: Composer,
    /// Agents of the project (the root folder's `chat` agent is the default one).
    agents: Vec<String>,
    /// The same agents with their permissions, for the side panel.
    agent_settings: Vec<AgentSetting>,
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
            composer: Composer::new(tr("ui.chats.placeholder"), WriteTo::Chat, window, cx),
            agents: vec![],
            agent_settings: vec![],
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
            self.agents = settings.agents.iter().map(|a| a.name.clone()).collect();
            self.agent_settings = settings.agents;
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

pub fn composer(shell: &mut Shell) -> &mut Composer {
    &mut shell.chats.composer
}

pub fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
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
    shell.new_task.prefill(project, &draft, window, cx);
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
                .text_size(px(theme::TEXT_META))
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
        .on_click(cx.listener(|this, _, _, cx| {
            let harnesses = viewmodel::chat_harnesses(&this.store.counters.harnesses);
            this.chats.toggle_form(&harnesses);
            cx.notify();
        })),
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
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title(chat)),
            )
            .child(
                div()
                    .truncate()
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
            .child(empty_state_icon(AppIcon::Chat, tr("ui.chats.empty")))
            .into_any_element();
    };

    let messages = viewmodel::chat_messages(&detail.entries);
    let busy = detail.live.is_some_and(|l| l.busy);
    let started = !detail.entries.is_empty() || detail.live.is_some();
    let source = AttachmentSource::Chat(detail.summary.id.clone());
    let status = busy.then(|| match &detail.writing {
        Some(file) => trf("ui.chats.writing", &[("file", file.clone())]),
        None => tr("ui.chats.working"),
    });
    let body = if messages.is_empty() && !busy {
        empty_conversation().into_any_element()
    } else {
        conversation::bubbles_with_status(
            &messages,
            status,
            "chat-messages",
            &source,
            &shell.store.thumbs,
            answer,
            cx,
        )
        .into_any_element()
    };
    let hint = viewmodel::message_hint(detail.live.as_ref(), true, !st.composer.images.is_empty());
    let composer = div()
        .w_full()
        .max_w(px(860.))
        .px_5()
        .pb_4()
        .child(conversation::render(
            &st.composer,
            "chat",
            &WriteTo::Chat,
            hint,
            cx,
        ));

    let files = side_panel(st, detail, cx);
    let header = header(detail, started, cx);
    let center = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .items_center()
        .child(header)
        // The same column as the composer: messages and the input line up.
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .max_w(px(860.))
                .flex()
                .flex_col()
                .child(body),
        )
        .child(composer);
    div()
        .size_full()
        .flex()
        .child(list)
        .child(center)
        .child(files)
        .into_any_element()
}

/// What a chat that never ran shows: what the agent can do, and that images can be pasted.
fn empty_conversation() -> impl IntoElement {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .p_8()
        .child(
            div()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.chats.empty_title")),
        )
        .child(
            div()
                .max_w(px(460.))
                .text_center()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.chats.empty_hint")),
        )
        .child(muted(tr("ui.chats.empty_image")))
}

/// Title, `harness · model`, state, and the actions of the chat.
fn header(detail: &ChatDetail, started: bool, cx: &mut Context<Shell>) -> AnyElement {
    let (state_key, state_kind) = viewmodel::chat_state(detail.live.as_ref(), started);
    let mut actions = div().flex().flex_none().items_center().gap_1().child(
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
    let mut row = div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .min_w_0()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title(&detail.summary)),
        )
        .child(
            div()
                .flex_none()
                .px_2p5()
                .py(px(2.))
                .rounded_full()
                .bg(c(theme::SURFACE_MUTED))
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(detail.summary.agent.clone()),
        )
        .child(tag(tr(state_key), state_kind))
        .child(div().flex_1())
        .child(actions);
    row = row.w_full();
    let mut header = div()
        .w_full()
        .flex()
        .flex_col()
        .gap_1()
        .px_6()
        .py_3p5()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(row);
    if detail.live.is_none() && started {
        header = header.child(muted(tr("ui.chats.stopped")));
    }
    header.into_any_element()
}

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
fn side_panel(st: &ChatsState, detail: &ChatDetail, cx: &mut Context<Shell>) -> AnyElement {
    let block = || div().flex().flex_col().gap_1p5();
    let heading = |name: AppIcon, text: SharedString| {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(theme::TEXT_SECONDARY))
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
                        .font_family(theme::MONO)
                        .text_size(px(theme::TEXT_META))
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
                        .font_family(theme::MONO)
                        .text_size(px(theme::TEXT_META))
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
            .text_size(px(theme::TEXT_SECONDARY))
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
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(summary),
    );
    permissions = permissions.child(
        div()
            .id("chat-perm-settings")
            .text_size(px(theme::TEXT_SECONDARY))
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
        .w(px(290.))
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
