//! The conversation of the project: the user says what they want, the agent answers with cards,
//! and a card does nothing before a click.

use gpui_kit::*;
use honeypot_client::project_sheet::SheetChange;
use honeypot_client::{AttachmentSource, ClientError, ConversationRef};
use honeypot_core::project_conversation::{Card, CardAction, CardState, TaskNews};
use honeypot_core::{RequestId, TaskId};
use jiff::Timestamp;

use super::overview::show_task;
use super::{Ask, Open, change, loading, parts, simply};
use crate::app::Shell;
use crate::screens::conversation::{self, WriteTo};
use crate::screens::pickers;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::launcher_name;
use honeypot_view::project_sheet::talk::{Piece, card_words, news_words, pieces};
use honeypot_view::viewmodel::{TagKind, day_words};

/// The conversation the message box writes in, once it is there.
pub fn reader(shell: &Shell) -> Option<ConversationRef> {
    let open = shell.sheets.open.as_ref()?;
    let chat = open.said.talk.as_ref()?.conversation.chat.clone()?;
    Some(ConversationRef::Chat(chat))
}

/// Sends what is written. The first message opens the conversation.
pub fn send(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(project) = shell.sheets.open.as_ref().map(|open| open.project.clone()) else {
        return;
    };
    let Some(message) = shell.sheets.composer.message(cx) else {
        return;
    };
    if let Some(open) = shell.sheets.open.as_ref() {
        open.talk_scroll.scroll_to_bottom();
    }
    conversation::post(
        shell,
        WriteTo::Project,
        None,
        message,
        window,
        cx,
        move |client, message| {
            let view = client.open_conversation(&project)?;
            let chat = view.conversation.chat;
            let chat = chat.ok_or_else(|| ClientError::NotFound(project.to_string()))?;
            client.send_chat(&chat, message)
        },
    );
}

fn answer(
    shell: &mut Shell,
    request: RequestId,
    allow: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(ConversationRef::Chat(chat)) = reader(shell) else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| client.answer_chat(&chat, &request, allow),
        |_, _, _, _| {},
    );
}

pub(super) fn settle(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let scroll = shell.sheets.open.as_ref().map(|o| o.talk_scroll.clone());
    conversation::settle(shell, &WriteTo::Project, scroll.as_ref(), window, cx);
}

pub(super) fn render(shell: &Shell, open: &Open, cx: &mut Context<Shell>) -> AnyElement {
    let Some(view) = open.said.talk.as_ref() else {
        return div().p(px(28.)).child(loading()).into_any_element();
    };
    let entries = open.chat.as_ref().map_or(&[][..], |chat| &chat.entries);
    let pieces = pieces(entries, view);
    let busy = open.chat.as_ref().and_then(|chat| chat.live.as_ref());
    let busy = busy.is_some_and(|live| live.busy);
    let going = conversation::going_bubbles(shell, &WriteTo::Project, cx);
    let body = if pieces.is_empty() && going.is_empty() && !busy {
        empty().into_any_element()
    } else {
        said(shell, open, pieces, going, busy, cx)
    };
    let composer = &shell.sheets.composer;
    let message = conversation::render(composer, "sheet-talk", &WriteTo::Project, None, cx);
    let foot = div()
        .flex()
        .flex_col()
        .flex_none()
        .px_3()
        .pb_3()
        .child(composer.boxed(message, cx))
        .child(muted(tr("ui.sheet.talk.hint")).px_4());
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .children(head(open, busy, cx))
        .child(body)
        .child(foot)
        .into_any_element()
}

/// Since when, and starting again.
fn head(open: &Open, busy: bool, cx: &mut Context<Shell>) -> Option<Div> {
    let started = open.said.talk.as_ref()?.conversation.started_at?;
    let line = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .px(px(28.))
        .py_2()
        .border_b_1()
        .border_color(c(theme::BORDER));
    if open.ask == Some(Ask::ForgetTalk) {
        let cancel = button("sheet-talk-no", tr("ui.sheet.cancel"), BtnKind::Secondary).on_click(
            cx.listener(|this, _, _, cx| {
                if let Some(open) = this.sheets.open.as_mut() {
                    open.ask = None;
                }
                cx.notify();
            }),
        );
        let go = button(
            "sheet-talk-yes",
            tr("ui.sheet.talk.new.yes"),
            BtnKind::Primary,
        );
        let go = parts::when_free(
            go,
            open.busy,
            cx.listener(|this, _, window, cx| {
                simply(this, SheetChange::ForgetConversation, window, cx)
            }),
        );
        let ask = tr("ui.sheet.talk.new.ask");
        return Some(
            line.child(div().flex_1().min_w(px(200.)).child(ask))
                .child(cancel)
                .child(go),
        );
    }
    let when = day_words(started, Timestamp::now());
    let when = trf("ui.sheet.talk.started", &[("when", when)]);
    let stop = busy.then(|| {
        icon_button(
            "sheet-talk-stop",
            AppIcon::StopTurn,
            tr("ui.sheet.talk.stop"),
            IconBtnKind::Danger,
        )
        .on_click(cx.listener(|this, _, window, cx| stop(this, window, cx)))
    });
    let new = icon_button(
        "sheet-talk-new",
        AppIcon::Erase,
        tr("ui.sheet.talk.new"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if let Some(open) = this.sheets.open.as_mut() {
            open.ask = Some(Ask::ForgetTalk);
        }
        cx.notify();
    }));
    Some(line.child(muted(when).flex_1()).children(stop).child(new))
}

fn stop(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(ConversationRef::Chat(chat)) = reader(shell) else {
        return;
    };
    shell.call(
        window,
        cx,
        move |client| client.stop_chat(&chat),
        |_, _, _, _| {},
    );
}

/// What the conversation is for, before the first message.
/// Nothing said yet. It scrolls in a small window.
fn empty() -> Stateful<Div> {
    let words = div()
        .flex()
        .flex_col()
        .min_h_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_8()
        .text_center()
        .child(icon_colored(
            AppIcon::Chat,
            ICON_EMPTY,
            theme::BORDER_STRONG,
        ))
        .child(
            div()
                .font_family(theme::display())
                .text_size(theme::text_title())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.sheet.talk.empty")),
        )
        .child(
            div()
                .max_w(px(480.))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.sheet.talk.empty.text")),
        )
        .child(muted(tr("ui.sheet.talk.empty.example")));
    div()
        .id("sheet-talk-empty")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .child(words)
}

fn said(
    shell: &Shell,
    open: &Open,
    pieces: Vec<Piece>,
    going: Vec<Div>,
    busy: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_4()
        .w_full()
        .max_w(px(820.))
        .py_5();
    let source = open.chat.as_ref();
    let source = source.map(|chat| AttachmentSource::Chat(chat.summary.id.clone()));
    let launcher = pickers::chosen(&shell.store, std::slice::from_ref(&open.project), None);
    for (n, piece) in pieces.iter().enumerate() {
        column = match piece {
            Piece::Said(messages) => column.children(source.as_ref().map(|source| {
                let id = format!("sheet-said-{n}");
                let thumbs = &shell.store.thumbs;
                conversation::column(messages, Vec::new(), None, &id, source, thumbs, answer, cx)
            })),
            Piece::Card(card) => column.child(card_line(open, card, launcher.as_deref(), cx)),
            Piece::News(news) => column.child(news_line(n, news, cx)),
        };
    }
    let column = column
        .children(going)
        .children(busy.then(|| conversation::working_line(tr("ui.chats.working"))));
    div()
        .id("sheet-talk-list")
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .min_h_0()
        .px(px(28.))
        .overflow_y_scroll()
        .track_scroll(&open.talk_scroll)
        .child(column)
        .into_any_element()
}

fn card_line(open: &Open, card: &Card, launcher: Option<&str>, cx: &mut Context<Shell>) -> Div {
    let new = matches!(card.action, CardAction::NewTask { .. });
    let sign = if new { AppIcon::Plus } else { AppIcon::Send };
    let (title, text) = card_words(card, launcher.filter(|_| new).map(launcher_name));
    let line = parts::line(false)
        .max_w(px(760.))
        .child(parts::sign(sign, false))
        .child(parts::words(title, text));
    match &card.state {
        CardState::Dismissed => line
            .opacity(FADED)
            .child(tag(tr("ui.sheet.card.dismissed"), TagKind::Info)),
        CardState::Accepted { done_in } => {
            let label = if new {
                "ui.sheet.card.created"
            } else {
                "ui.sheet.card.sent"
            };
            line.child(tag(tr(label), TagKind::Ok)).child(see_task(
                &format!("sheet-card-{}", card.id),
                done_in,
                cx,
            ))
        }
        CardState::Waiting => line.child(answers(open, card, new, launcher, cx)),
    }
}

fn see_task(id: &str, task: &TaskId, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = task.clone();
    button(
        SharedString::from(id.to_owned()),
        tr("ui.sheet.card.open"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| show_task(this, &task, window, cx)))
}

/// Accepts the idea. `launch`: what the new task starts with, at once.
fn accept(
    shell: &mut Shell,
    id: &str,
    launch: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let id = id.to_owned();
    let what = SheetChange::AcceptCard { id, launch };
    change(shell, what, window, cx, |shell, made, _, _| {
        super::say_not_started(shell, made.launch_error);
    });
}

fn answers(
    open: &Open,
    card: &Card,
    new: bool,
    launcher: Option<&str>,
    cx: &mut Context<Shell>,
) -> Div {
    let key = |what: &str| SharedString::from(format!("sheet-{what}-{}", card.id));
    let id = card.id.clone();
    let dismiss = icon_button(
        key("dismiss"),
        AppIcon::Close,
        tr("ui.sheet.card.dismiss"),
        IconBtnKind::Ghost,
    );
    let dismiss = parts::when_free(
        dismiss,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            simply(this, SheetChange::DismissCard(id.clone()), window, cx)
        }),
    );
    let bar = parts::buttons().child(dismiss);
    let act =
        |name: &str, label: &str, main: bool, launch: Option<String>, cx: &mut Context<Shell>| {
            let kind = if main {
                BtnKind::Primary
            } else {
                BtnKind::Secondary
            };
            let id = card.id.clone();
            parts::when_free(
                card_button(button(key(name), tr(label), kind)),
                open.busy,
                cx.listener(move |this, _, window, cx| {
                    accept(this, &id, launch.clone(), window, cx)
                }),
            )
        };
    if !new {
        return bar.child(act("send", "ui.sheet.card.send", true, None, cx));
    }
    let launch = launcher.map(str::to_owned);
    let create = act("create", "ui.sheet.card.create", launch.is_none(), None, cx);
    bar.child(create).children(
        launch.map(|launch| act("launch", "ui.sheet.card.launch", true, Some(launch), cx)),
    )
}

fn news_line(n: usize, news: &TaskNews, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(icon(AppIcon::Bell, ICON))
        .child(div().min_w_0().child(news_words(news)))
        .child(low(see_task(&format!("sheet-news-{n}"), &news.task, cx)))
}
