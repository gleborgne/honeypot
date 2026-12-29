//! Free chat (Chat.dc.html, §9): a conversation with an agent in the project's home folder,
//! outside any task. Text and images; the agent's permission requests are answered here.

use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::{ChatId, ProjectId, RequestId};

use crate::app::Shell;
use crate::screens::account_choice;
use crate::screens::conversation::{self, Composer, WriteTo};
use crate::screens::thread::agent_controls::live_engine;
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layers::{self, Shade};
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::chat_layout::ChatLayout;
use honeypot_view::own_commands::{self, Reach};
use honeypot_view::viewmodel;

mod afresh;
mod details;
mod heading;
mod list;
mod new_chat;

pub use afresh::start_afresh;

/// A panel that has no room beside the conversation, opened over it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drawer {
    /// The chats of the project.
    List,
    /// The folder, the changed files, the permissions.
    Details,
}

pub struct ChatsState {
    project: Option<ProjectId>,
    list: Vec<ChatSummary>,
    selected: Option<ChatId>,
    detail: Option<ChatDetail>,
    composer: Composer,
    /// The place in the conversation.
    scroll: ScrollHandle,
    /// Agents of the project (the root folder's `chat` agent is the default one).
    agents: Vec<String>,
    /// The same agents with their permissions, for the side panel.
    agent_settings: Vec<AgentSetting>,
    /// The "new chat" panel: agent (`None` = default), harness (`None` = the agent's) and model.
    form_open: bool,
    form_agent: Option<String>,
    form_harness: Option<String>,
    form_model: Entity<InputState>,
    drawer: Option<Drawer>,
}

impl ChatsState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            project: None,
            list: vec![],
            selected: None,
            detail: None,
            composer: Composer::new(tr("ui.chats.placeholder"), WriteTo::Chat, window, cx),
            scroll: ScrollHandle::new(),
            agents: vec![],
            agent_settings: vec![],
            form_open: false,
            form_agent: None,
            form_harness: None,
            form_model: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("ui.chats.new_model_placeholder"))
            }),
            drawer: None,
        }
    }

    /// Esc: puts the opened drawer away.
    pub fn close_drawer(&mut self) -> bool {
        self.drawer.take().is_some()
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

    /// The selected chat, once read.
    fn open(&self) -> Option<&ChatDetail> {
        let detail = self.detail.as_ref()?;
        (self.selected.as_ref() == Some(&detail.summary.id)).then_some(detail)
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

pub fn selected(shell: &Shell) -> Option<ChatId> {
    shell.chats.selected.clone()
}

/// What the commands of HoneyPot can do in the open chat. Its settings change even when it does
/// not run: its next session takes them.
pub fn reach(shell: &Shell) -> Reach {
    let Some(detail) = shell.chats.open() else {
        return Reach::default();
    };
    Reach {
        harness: crate::harness_check::normalize(own_commands::chat_harness(&detail.summary)),
        state: detail.conversation.clone(),
        adjustable: true,
        free_chat: true,
    }
}

pub fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(chat) = shell.chats.selected.clone() else {
        return;
    };
    let Some(message) = shell.chats.composer.message(cx) else {
        return;
    };
    let to = conversation::WriteTo::Chat;
    conversation::deliver(
        shell,
        to,
        None,
        message,
        window,
        cx,
        move |client, message| client.send_chat(&chat, message),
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

/// What the human may answer in the open discussion.
pub fn suggestion(shell: &Shell) -> Option<String> {
    let detail = shell.chats.detail.as_ref()?;
    let busy = detail.live.is_some_and(|live| live.busy);
    detail.conversation.suggestion.clone().filter(|_| !busy)
}

fn title(summary: &ChatSummary) -> String {
    if summary.title.trim().is_empty() {
        tr("ui.chats.untitled").to_string()
    } else {
        summary.title.clone()
    }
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

/// Opens the new-task dialog with a task drafted from the conversation (§9): the human reads,
/// corrects and saves it there.
fn task_from_chat(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(project), Some(detail)) = (shell.chats.project.clone(), shell.chats.detail.as_ref())
    else {
        return;
    };
    let draft = viewmodel::task_draft(&detail.entries);
    super::new_task::open(shell, window, cx);
    shell.new_task.prefill(project, &draft, window, cx);
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let window_width = viewport_width(window);
    let layout = ChatLayout::of_window(window_width);
    // A drawer whose panel came back beside the conversation has nothing left to show.
    let beside = match shell.chats.drawer {
        Some(Drawer::List) => layout.list,
        Some(Drawer::Details) => layout.details,
        None => false,
    };
    if beside {
        shell.chats.drawer = None;
    }
    let scroll = shell.chats.scroll.clone();
    conversation::settle(shell, &WriteTo::Chat, Some(&scroll), window, cx);
    let filter = shell.project_filter(false, cx);
    let shell = &*shell;
    let st = &shell.chats;
    let Some(detail) = st.detail.as_ref() else {
        return div()
            .size_full()
            .flex()
            .child(list::list(shell, filter, cx))
            .child(empty_state_icon(AppIcon::Chat, tr("ui.chats.empty")))
            .into_any_element();
    };

    let messages = viewmodel::chat_messages(&detail.entries);
    let busy = detail.live.is_some_and(|l| l.busy);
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
        .track_scroll(&scroll)
        .into_any_element()
    };
    let hint = viewmodel::message_hint(detail.live.as_ref(), true, !st.composer.images.is_empty());
    let reach = reach(shell);
    let controls = reach.state.controls;
    let mut extras = conversation::Extras::default();
    if !st.composer.folded() && (controls.model || controls.effort) {
        let field = st.composer.input.entity_id();
        let to = ConversationRef::Chat(detail.summary.id.clone());
        let (harness, state) = (reach.harness, &reach.state);
        let engine = live_engine(shell, "chat-model", field, harness, state, to, cx);
        extras.right.push(engine.into_any_element());
    }
    let hint = hint.filter(|_| !st.composer.folded());
    let message = conversation::write_box(&st.composer, "chat", &WriteTo::Chat, extras, cx);
    let composer = div()
        .w_full()
        .max_w(px(860.))
        .px_5()
        .map(|foot| {
            if st.composer.folded() {
                foot.pb_1()
            } else {
                foot.pb_4()
            }
        })
        .children(account_choice::of_chat(shell, detail, cx))
        .children(hint.map(|key| muted(tr(key)).pb_2()))
        .child(message);

    let header = heading::heading(shell, detail, layout, layout.conversation(window_width), cx);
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
    let (beside, over) = if layout.list {
        (Some(list::list(shell, filter, cx)), None)
    } else {
        (None, Some(filter))
    };
    div()
        .relative()
        .size_full()
        .flex()
        .children(beside)
        .child(center)
        .children(layout.details.then(|| details::side_panel(st, detail, cx)))
        .children(st.drawer.map(|open| drawer(shell, detail, open, over, cx)))
        .into_any_element()
}

/// The panel opened over the conversation. The conversation stays as it was underneath: its
/// place, and the words being written.
/// `filter`: the choice of the project, for the list.
fn drawer(
    shell: &Shell,
    detail: &ChatDetail,
    open: Drawer,
    filter: Option<Div>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let close = |this: &mut Shell, cx: &mut Context<Shell>| {
        this.chats.drawer = None;
        cx.notify();
    };
    let (name, panel) = match open {
        Drawer::List => (
            tr("ui.chats.picker_title"),
            list::list(shell, filter.unwrap_or_else(div), cx),
        ),
        Drawer::Details => (
            tr("ui.chats.details"),
            details::side_panel(&shell.chats, detail, cx),
        ),
    };
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .pl_4()
        .pr_2()
        .py_2()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
        .child(
            icon_button(
                "chat-drawer-close",
                AppIcon::Close,
                tr("ui.chats.drawer_close"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| close(this, cx))),
        );
    let shape = div()
        .id("chat-drawer")
        .occlude()
        .absolute()
        .top_0()
        .bottom_0()
        .flex()
        .flex_col()
        .bg(c(theme::BG))
        .shadow(theme::shadow_floating())
        .role(Role::Group)
        .aria_label(name)
        .child(head)
        .child(div().flex().flex_1().min_h_0().child(panel));
    let beside = div()
        .id("chat-drawer-beside")
        .absolute()
        .size_full()
        .on_click(cx.listener(move |this, _, _, cx| close(this, cx)));
    layers::over("chat-drawer-scrim", Shade::Dialog, |layer| {
        layer.child(beside).child(match open {
            Drawer::List => shape.left_0(),
            Drawer::Details => shape.right_0(),
        })
    })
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
                .font_family(theme::display())
                .text_size(theme::text_title())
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
