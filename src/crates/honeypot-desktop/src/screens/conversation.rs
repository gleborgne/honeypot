//! A conversation with an agent, shared by the free chats and the cockpit: the bubbles of its
//! transcript, and the message box (text, images pasted from the
//! clipboard or picked from disk, a hint about how the agent will read the message).
//!
//! Limits and wording come from `viewmodel` (unit-tested); this module only wires GPUI.

mod fold;
mod leaving;
mod pictures;
mod sending;
mod slash_menu;
mod suggestion;
mod write_box;

pub use fold::settle;
pub use leaving::{Going, Messages, follow, going, going_bubbles, post, show_going};
pub use pictures::{DRAWN, SENT, stored_image, stored_images};
pub use sending::deliver_then;
pub use write_box::{Extras, write_box};

use std::path::Path;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::Shell;
use crate::dictation;
use crate::screens::background_row::background_row;
use crate::screens::{chats, cockpit, cut_notice, project_sheet, thread};
use crate::store::Side;
use honeypot_client::{AttachmentSource, ConversationRef, ImageAttachment, OutgoingMessage};
use honeypot_core::{RequestId, TaskId};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::images::{self, Thumbs};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::own_commands::Reach;
use honeypot_view::tabs::Tab;
use honeypot_view::viewmodel::{self, ChatMessage, TagKind};

/// The message boxes of the app: where each one is kept, and who reads what it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteTo {
    Chat,
    /// An agent of the run shown by the technical details.
    Run,
    /// A task, or one of its agents: the box of this tab.
    Task(TaskId, Tab),
    /// The conversation of the project whose sheet is open.
    Project,
}

impl WriteTo {
    /// `None`: its tab was closed meanwhile.
    fn composer<'a>(&self, shell: &'a mut Shell) -> Option<&'a mut Composer> {
        match self {
            Self::Chat => Some(chats::composer(shell)),
            Self::Run => Some(cockpit::composer(shell)),
            Self::Task(task, tab) => shell.thread.composer(task, tab),
            Self::Project => Some(shell.sheets.composer()),
        }
    }

    /// Its box is there, drawn or not.
    fn has_field(&self, shell: &Shell) -> bool {
        match self {
            Self::Task(task, tab) => shell.thread.has_composer(task, tab),
            Self::Chat | Self::Run | Self::Project => true,
        }
    }

    /// The conversation it writes in. `None`: not one agent in particular.
    fn reader(&self, shell: &Shell) -> Option<ConversationRef> {
        match self {
            Self::Chat => chats::selected(shell).map(ConversationRef::Chat),
            Self::Run => cockpit::message_reader(shell).map(ConversationRef::Agent),
            Self::Task(_, Tab::Agent(agent)) => Some(ConversationRef::Agent(agent.clone())),
            Self::Task(..) => None,
            Self::Project => project_sheet::reader(shell),
        }
    }

    /// What the machine of this conversation said.
    fn side<'a>(&self, shell: &'a Shell) -> &'a Side {
        match self {
            Self::Chat | Self::Project => &shell.store,
            Self::Run | Self::Task(..) => shell.open_side(),
        }
    }

    /// What the commands of HoneyPot can do there.
    fn reach(&self, shell: &Shell) -> Reach {
        match self {
            Self::Chat => chats::reach(shell),
            Self::Run => cockpit::message_reach(shell),
            Self::Task(task, tab) => thread::reach(shell, task, tab),
            Self::Project => Reach::default(),
        }
    }

    /// Its machine does not answer: nothing can be sent, the text stays.
    fn is_held(&self, shell: &Shell) -> bool {
        match self {
            Self::Chat | Self::Project => false,
            Self::Run => cut_notice::open_is_quiet(shell),
            Self::Task(task, _) => shell.store.is_quiet(task),
        }
    }

    fn send(&self, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        if self.is_held(shell) || self.composer(shell).is_none_or(|c| c.is_sending()) {
            return;
        }
        if let Some(input) = self.composer(shell).map(|c| c.input.clone()) {
            dictation::leave(shell, &input.into());
        }
        if slash_menu::run_own(shell, self, window, cx) {
            return;
        }
        match self {
            Self::Chat => chats::send(shell, window, cx),
            Self::Run => cockpit::send_message(shell, window, cx),
            Self::Task(task, tab) => thread::send(shell, task, tab, window, cx),
            Self::Project => project_sheet::send(shell, window, cx),
        }
    }
}

pub struct Composer {
    pub input: Entity<TextareaState>,
    reply: suggestion::Suggestion,
    filled: bool,
    pub images: Vec<ImageAttachment>,
    /// One preview per picked image, in the same order (built once, not at each frame).
    previews: Vec<Arc<Image>>,
    /// Images pasted so far (names them `image-1.png`, `image-2.png`...).
    pasted: usize,
    /// The commands of the harness, while the human writes a `/`.
    pub commands: slash_menu::SlashMenu,
    fold: fold::Fold,
    /// What starts a new agent: the page waits for it.
    sending: Option<sending::Sending>,
}

impl Composer {
    pub fn new(
        placeholder: SharedString,
        to: WriteTo,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let reply = suggestion::Suggestion::new(placeholder.clone());
        // Enter sends, Shift+Enter goes to the next line.
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(placeholder)
        });
        cx.subscribe_in(
            &input,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => to.send(shell, window, cx),
                InputEvent::Change => slash_menu::text_changed(shell, &to, window, cx),
                _ => {}
            },
        )
        .detach();
        Self {
            input,
            reply,
            filled: false,
            images: Vec::new(),
            previews: Vec::new(),
            pasted: 0,
            commands: Default::default(),
            fold: fold::Fold::new(cx),
            sending: None,
        }
    }

    /// The message to send, if there is something to send.
    pub fn message(&self, cx: &App) -> Option<OutgoingMessage> {
        let text = self.input.read(cx).value().trim().to_string();
        viewmodel::can_send(&text, &self.images).then(|| OutgoingMessage {
            text,
            images: self.images.clone(),
            hold: false,
            id: None,
        })
    }
}

/// Adds images to a composer; a refused one goes to the error banner.
fn add_images(shell: &mut Shell, to: &WriteTo, images: Vec<Result<ImageAttachment, String>>) {
    for image in images {
        let refused = match image {
            Ok(mut image) => {
                let Some(composer) = to.composer(shell) else {
                    return;
                };
                if image.name.is_empty() {
                    composer.pasted += 1;
                    image.name = viewmodel::pasted_image_name(composer.pasted, &image.media_type);
                }
                let preview = Arc::new(Image::from_bytes(
                    images::format_of(&image.media_type),
                    image.bytes.clone(),
                ));
                match viewmodel::attach_image(&mut composer.images, image) {
                    Ok(()) => {
                        composer.previews.push(preview);
                        None
                    }
                    Err(key) => Some(tr(key).to_string()),
                }
            }
            Err(why) => Some(why),
        };
        if let Some(why) = refused {
            shell.store.error = Some(why.into());
        }
    }
}

/// An image file: its bytes and media type, or why it cannot be sent.
fn read_image(path: &Path) -> Result<ImageAttachment, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let media_type = viewmodel::image_media_type(&name)
        .ok_or_else(|| tr("ui.message.image_type").to_string())?;
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > viewmodel::MAX_IMAGE_BYTES as u64 {
        return Err(tr("ui.message.image_too_large").to_string());
    }
    let bytes = std::fs::read(path)
        .map_err(|_| trf("ui.message.unreadable", &[("file", name.clone())]).to_string())?;
    Ok(ImageAttachment {
        name,
        media_type: media_type.to_owned(),
        bytes,
    })
}

/// The images of a clipboard item: copied images, and copied image files. Pasted images get
/// their name when added. Word or Excel put a picture of the copied text next to it: the text is
/// what the human wants, so that picture is left out.
fn clipboard_images(item: &ClipboardItem) -> Vec<Result<ImageAttachment, String>> {
    let has_text = item.text().is_some_and(|text| !text.trim().is_empty());
    let mut out = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(_) if has_text => {}
            ClipboardEntry::Image(image) => out.push(Ok(ImageAttachment {
                name: String::new(),
                media_type: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            })),
            ClipboardEntry::ExternalPaths(paths) => out.extend(
                paths
                    .paths()
                    .iter()
                    .filter(|p| viewmodel::image_media_type(&p.to_string_lossy()).is_some())
                    .map(|p| read_image(p)),
            ),
            ClipboardEntry::String(_) => {}
        }
    }
    out
}

/// Opens the system file picker and adds the chosen images.
fn pick_files(to: WriteTo, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(tr("ui.message.pick_images")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let images: Vec<_> = paths.iter().map(|p| read_image(p)).collect();
        let _ = this.update(cx, |shell, cx| {
            add_images(shell, &to, images);
            cx.notify();
        });
    })
    .detach();
}

/// The message box: picked images, the hint (i18n key), the attach button, the input and the
/// send button. `id` keeps element ids apart when two composers exist. Folded, the hint waits.
/// The caller puts it in [`Composer::boxed`].
pub fn render(
    composer: &Composer,
    id: &'static str,
    to: &WriteTo,
    hint: Option<&'static str>,
    cx: &mut Context<Shell>,
) -> Div {
    let send = to.clone();
    let send_id = SharedString::from(format!("{id}-send"));
    let send_button = if composer.is_sending() {
        sending::turning(square_ground(send_id), id)
    } else {
        button_with_icon(
            send_id,
            AppIcon::Send,
            tr("ui.chats.send"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(move |shell, _, window, cx| send.send(shell, window, cx)))
    };
    let mut column = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_2()
        .px_4()
        .map(|line| {
            if composer.folded() {
                line.py_1()
            } else {
                line.py_3()
            }
        })
        .border_t_1()
        .border_color(c(theme::BORDER));
    if let Some(chips) = image_chips(composer, id, to, cx) {
        column = column.child(chips);
    }
    if let Some(key) = hint.filter(|_| !composer.folded()) {
        column = column.child(muted(tr(key)));
    }
    column.child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(composer.while_free(
                icon_button(
                    SharedString::from(format!("{id}-attach")),
                    AppIcon::Attach,
                    tr("ui.icons.attach_image"),
                    IconBtnKind::Ghost,
                ),
                cx,
                to,
                |to, _, window, cx| pick_files(to.clone(), window, cx),
            ))
            .child(composer.microphone(id, None, cx))
            .child(div().flex_1().min_w_0().child(slash_menu::around(
                text_input(composer, to, cx),
                composer,
                to,
                cx,
            )))
            .child(send_button),
    )
}

/// The images picked for the message, each with "remove".
fn image_chips(
    composer: &Composer,
    id: &'static str,
    to: &WriteTo,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if composer.images.is_empty() {
        return None;
    }
    let mut chips = div().flex().flex_wrap().gap_2();
    {
        for (n, image) in composer.images.iter().enumerate() {
            chips = chips.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded(theme::radius_small())
                    .bg(c(theme::SURFACE_MUTED))
                    .text_size(theme::text_meta())
                    .children(composer.previews.get(n).cloned().map(|preview| {
                        pictures::thumbnail(
                            SharedString::from(format!("{id}-preview-{n}")),
                            preview,
                            28.,
                            cx,
                        )
                    }))
                    .child(format!(
                        "{} · {} KB",
                        image.name,
                        image.bytes.len().div_ceil(1024)
                    ))
                    .child(composer.while_free(
                        icon_button(
                            SharedString::from(format!("{id}-remove-{n}")),
                            AppIcon::Close,
                            tr("ui.icons.remove_image"),
                            IconBtnKind::Danger,
                        ),
                        cx,
                        to,
                        move |to, shell, _, cx| {
                            if let Some(composer) = to.composer(shell)
                                && n < composer.images.len()
                            {
                                composer.images.remove(n);
                                composer.previews.remove(n);
                            }
                            cx.notify();
                        },
                    )),
            );
        }
    }
    Some(chips)
}

/// The text field; an image pasted in it joins the message.
fn text_input(composer: &Composer, to: &WriteTo, cx: &mut Context<Shell>) -> Textarea {
    let weak = cx.weak_entity();
    let to = to.clone();
    Textarea::new(&composer.input)
        .disabled(composer.is_sending())
        .on_paste(move |item, _, app| {
            let images = clipboard_images(item);
            if images.is_empty() {
                return false;
            }
            let _ = weak.update(app, |shell, cx| {
                add_images(shell, &to, images);
                cx.notify();
            });
            true
        })
}

/// The icon of a tool chip: what the agent did.
pub fn tool_icon(tool: &viewmodel::ToolUse) -> AppIcon {
    match tool {
        viewmodel::ToolUse::Read(_) => AppIcon::FileRead,
        viewmodel::ToolUse::Write(_) => AppIcon::FileWrite,
        viewmodel::ToolUse::Command(_) => AppIcon::Terminal,
        viewmodel::ToolUse::Web(_) => AppIcon::Web,
        viewmodel::ToolUse::Other { .. } => AppIcon::Tool,
    }
}

/// Answers a permission shown in a conversation: `(request, allow)`.
pub type Answer = fn(&mut Shell, RequestId, bool, &mut Window, &mut Context<Shell>);

/// The bubbles of a conversation, oldest first, the messages on their way (`going`), and a "working" line while a turn runs.
/// `source` says where the images of the messages are served from.
#[allow(clippy::too_many_arguments)]
pub fn bubbles(
    messages: &[ChatMessage],
    going: Vec<Div>,
    busy: bool,
    id: &'static str,
    source: &AttachmentSource,
    thumbs: &Thumbs,
    answer: Answer,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    bubbles_with_status(
        messages,
        going,
        busy.then(|| tr("ui.chats.working")),
        id,
        source,
        thumbs,
        answer,
        cx,
    )
}

/// The "the agent is working" line: a green dot and what the agent is doing.
pub fn working_line(text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(status_dot(Some(theme::SUCCESS)))
        .child(text)
}

/// Same as [`bubbles`] with the text of the working line (`None`: no turn is running).
#[allow(clippy::too_many_arguments)]
pub fn bubbles_with_status(
    messages: &[ChatMessage],
    going: Vec<Div>,
    status: Option<SharedString>,
    id: &'static str,
    source: &AttachmentSource,
    thumbs: &Thumbs,
    answer: Answer,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    // The scroller takes the whole width; the conversation is a centered column inside it.
    let list = div()
        .id(id)
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .px_5()
        .overflow_y_scroll();
    list.child(column(messages, going, status, id, source, thumbs, answer, cx).py_5())
}

/// What the human said, in the free chats and the technical details.
fn my_bubble() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .max_w(px(560.))
        .px_3p5()
        .py_2p5()
        .rounded(theme::radius_section())
        .rounded_br(theme::radius_tiny())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
}

/// The bubbles alone, for a place that scrolls by itself.
#[allow(clippy::too_many_arguments)]
pub fn column(
    messages: &[ChatMessage],
    going: Vec<Div>,
    status: Option<SharedString>,
    id: &str,
    source: &AttachmentSource,
    thumbs: &Thumbs,
    answer: Answer,
    cx: &mut Context<Shell>,
) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_4()
        .w_full()
        .max_w(px(820.));
    for (n, message) in messages.iter().enumerate() {
        column = column.child(match message {
            ChatMessage::User {
                text,
                images,
                waiting,
                ..
            } => {
                let mut bubble = my_bubble();
                if !text.is_empty() {
                    bubble = bubble.child(selectable(format!("{id}-said-{n}"), text.clone()));
                }
                if !images.is_empty() {
                    let id = format!("{id}-image-{n}");
                    bubble = bubble.child(stored_images(&id, source, images, SENT, thumbs, cx));
                }
                if *waiting {
                    bubble = bubble.child(
                        div()
                            .text_size(theme::text_secondary())
                            .text_color(c(theme::INVERSE_MUTED))
                            .child(tr("ui.chats.waiting")),
                    );
                }
                div().flex().justify_end().child(bubble)
            }
            ChatMessage::Agent {
                text,
                tools,
                images,
            } => {
                // The tool chips sit above the words of the agent, as in the mockup.
                let mut group = div().flex().flex_col().gap_2().min_w_0().max_w(px(720.));
                if !tools.is_empty() {
                    let mut chips = div().flex().flex_wrap().gap_1p5();
                    for tool in tools {
                        chips = chips.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py(px(2.))
                                .rounded(theme::radius_tiny())
                                .bg(c(theme::SURFACE_MUTED))
                                .text_size(theme::text_meta())
                                .font_family(theme::mono())
                                .text_color(c(theme::TEXT_STRONG_MUTED))
                                .child(icon_colored(
                                    tool_icon(tool),
                                    ICON_SMALL,
                                    theme::TEXT_SUBTLE,
                                ))
                                .child(viewmodel::tool_chip_text(tool)),
                        );
                    }
                    group = group.child(chips);
                }
                if !text.is_empty() {
                    let mut bubble = div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_3p5()
                        .py_2p5()
                        .rounded(theme::radius_section())
                        .rounded_bl(theme::radius_tiny())
                        .bg(c(theme::SURFACE_SOFT))
                        .border_1()
                        .border_color(c(theme::BORDER));
                    bubble = bubble.child(
                        markdown(
                            SharedString::from(format!("{id}-text-{n}")),
                            text.join("\n\n"),
                        )
                        .selectable(true),
                    );
                    group = group.child(bubble);
                }
                if !images.is_empty() {
                    let id = format!("{id}-drawn-{n}");
                    group = group.child(stored_images(&id, source, images, DRAWN, thumbs, cx));
                }
                div().flex().child(group)
            }
            ChatMessage::Permission {
                request,
                tool,
                facts,
                decision,
                answered_at,
            } => {
                // What is asked: the category and the "irreversible" hint, from the tool call.
                let mut hints = div().flex().flex_wrap().items_center().gap_1p5();
                for category in &facts.categories {
                    hints = hints.child(tag(tr(category.label_key()), TagKind::Info));
                }
                if facts.irreversible {
                    hints = hints.child(tag(tr("ui.permission.irreversible"), TagKind::Bad));
                }
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(theme::radius())
                    .border_1()
                    .border_color(c(theme::BORDER))
                    .child(icon_colored(
                        AppIcon::Permission,
                        ICON,
                        theme::ACCENT_TEXT_ON_SOFT,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(trf(
                                "ui.chats.permission",
                                &[("tool", viewmodel::tool_use_text(tool))],
                            ))
                            .children(
                                (decision.is_none() && !facts.categories.is_empty())
                                    .then_some(hints),
                            ),
                    );
                // Once answered, the buttons give way to what was answered and when.
                let answered = |allowed: bool| -> Div {
                    let (key, kind) = if allowed {
                        ("ui.chats.allowed_at", TagKind::Ok)
                    } else {
                        ("ui.chats.denied_at", TagKind::Bad)
                    };
                    match answered_at {
                        Some(at) => tag(trf(key, &[("time", viewmodel::clock_time(*at))]), kind),
                        None if allowed => tag(tr("ui.chats.allowed"), kind),
                        None => tag(tr("ui.chats.denied"), kind),
                    }
                };
                row = match decision {
                    Some(allowed) => row.child(answered(*allowed)),
                    None => {
                        let (allow, deny) = (request.clone(), request.clone());
                        row.child(
                            button(
                                SharedString::from(format!("{id}-allow-{n}")),
                                tr("ui.chats.allow"),
                                BtnKind::Primary,
                            )
                            .on_click(cx.listener(
                                move |shell, _, window, cx| {
                                    answer(shell, allow.clone(), true, window, cx)
                                },
                            )),
                        )
                        .child(
                            button(
                                SharedString::from(format!("{id}-deny-{n}")),
                                tr("ui.chats.deny"),
                                BtnKind::Danger,
                            )
                            .on_click(cx.listener(
                                move |shell, _, window, cx| {
                                    answer(shell, deny.clone(), false, window, cx)
                                },
                            )),
                        )
                    }
                };
                row
            }
            ChatMessage::Background(line) => background_row(id, line, status.is_some()),
            ChatMessage::Note(text) => div()
                .flex()
                .gap_2()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::Accounts, ICON))
                .child(div().min_w_0().child(text.clone())),
            ChatMessage::Error(text) => div()
                .px_3()
                .py_2()
                .rounded(theme::radius())
                .bg(c(theme::DANGER_BG))
                .text_color(c(theme::DANGER))
                .child(selectable(format!("{id}-error-{n}"), text.clone())),
        });
    }
    column = column.children(going);
    if let Some(status) = status {
        column = column.child(working_line(status));
    }
    column
}

#[cfg(test)]
mod tests {
    // Explicit imports: the glob of gpui_kit would shadow the std test attribute.
    use super::clipboard_images;
    use gpui_kit::{ClipboardEntry, ClipboardItem, ClipboardString, Image, ImageFormat};

    fn picture() -> ClipboardEntry {
        ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![1, 2, 3]))
    }

    fn text(text: &str) -> ClipboardEntry {
        ClipboardEntry::String(ClipboardString::new(text.to_owned()))
    }

    #[test]
    fn a_copied_picture_joins_the_message() {
        let item = ClipboardItem {
            entries: vec![picture()],
        };
        assert_eq!(clipboard_images(&item).len(), 1);
    }

    #[test]
    fn text_copied_with_its_picture_is_pasted_as_text() {
        for entries in [
            vec![text("a cell"), picture()],
            vec![picture(), text("a cell")],
        ] {
            assert!(clipboard_images(&ClipboardItem { entries }).is_empty());
        }
    }

    #[test]
    fn an_empty_text_does_not_hide_the_picture() {
        let item = ClipboardItem {
            entries: vec![text(" "), picture()],
        };
        assert_eq!(clipboard_images(&item).len(), 1);
    }
}
