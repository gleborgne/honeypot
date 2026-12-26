//! "Copy as a pull request description" of a finished task, or of one to review: the text, what it
//! is made of, and one dark button. It opens at once on the text HoneyPot makes alone; the
//! concierge then writes it better (`honeypot-view/src/pull_request.rs` says what is shown).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::prefs;
use crate::screens::pickers::{Menu, menu_box, toggle};
use crate::screens::{description, lifecycle};
use honeypot_client::{ClientError, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::pull_request::{self, Author, Description, Draft, Known, Question};

/// Height of what is around the text, for a low window.
const AROUND: f32 = 300.;
/// Side of the button of the language.
const SMALL: f32 = 32.;
/// Looks at the logbook while its first answer is on its way.
const LOOKS: usize = 40;

/// The next number of a dialog.
static SERIAL: AtomicU64 = AtomicU64::new(1);

pub struct PullRequestDialog {
    /// An answer asked by another dialog, on the same task even, is not for this one.
    serial: u64,
    task: TaskId,
    /// The project whose language is remembered; empty: a task without one.
    project: String,
    known: Known,
    draft: Draft,
    language: String,
}

/// Opens the dialog on the text of HoneyPot, and asks the concierge for a better one.
pub fn open(shell: &mut Shell, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
    if show(shell, task) {
        read_logbook(shell, window, cx);
        write(shell, false, window, cx);
    }
    cx.notify();
}

fn show(shell: &mut Shell, task: &TaskId) -> bool {
    let Some(row) = shell.store.board_task(task) else {
        return false;
    };
    let project = row.projects.first().map_or("", |id| id.as_str()).to_owned();
    let book = shell.store.at(task).client.logbook(task);
    shell.pull_request = Some(PullRequestDialog {
        serial: SERIAL.fetch_add(1, Ordering::Relaxed),
        task: task.clone(),
        known: Known::of(row, &book.unwrap_or_default()),
        draft: Draft::default(),
        language: pull_request::language(prefs::pull_request_language(&project)),
        project,
    });
    true
}

/// The first answer of the logbook may come after the dialog.
fn read_logbook(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let dialog = shell.pull_request.as_ref();
    let Some((task, serial)) = dialog.map(|d| (d.task.clone(), d.serial)) else {
        return;
    };
    let asked = task.clone();
    let job = move |client: &dyn ServiceClient| {
        for _ in 0..LOOKS {
            match client.logbook(&asked) {
                Err(ClientError::Loading) => std::thread::sleep(Duration::from_millis(50)),
                book => return book.ok(),
            }
        }
        None
    };
    let client = Arc::clone(&shell.store.at(&task).client);
    description::spawn_on(client, window, cx, job, move |shell, book, _, cx| {
        let known = book.and_then(|book| Some(Known::of(shell.store.board_task(&task)?, &book)));
        let dialog = shell.pull_request.as_mut();
        let dialog = dialog.filter(|d| d.serial == serial && !d.draft.copied);
        if let (Some(dialog), Some(known)) = (dialog, known) {
            dialog.known = known;
            cx.notify();
        }
    });
}

/// Asks for a text in the language of the dialog. `again`: another one than the service keeps.
fn write(shell: &mut Shell, again: bool, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(dialog) = shell.pull_request.as_mut() {
        let asked = dialog.draft.ask(&dialog.language, again);
        send(shell, asked, window, cx);
    }
}

/// The question that failed, once more.
fn retry(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(dialog) = shell.pull_request.as_mut() {
        let asked = dialog.draft.retry();
        send(shell, asked, window, cx);
    }
}

fn send(shell: &mut Shell, asked: Question, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.pull_request.as_ref() else {
        return;
    };
    let (task, serial) = (dialog.task.clone(), dialog.serial);
    let (sent, wanted) = (task.clone(), asked.clone());
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.pull_request_text(&sent, &wanted.language, wanted.again),
        move |shell, text, _, cx| {
            let dialog = shell.pull_request.as_mut();
            if let Some(dialog) = dialog.filter(|d| d.serial == serial) {
                dialog.draft.answer(&asked, text.ok());
                cx.notify();
            }
        },
    );
    cx.notify();
}

/// The button of the head of the task.
pub fn copy_square(task: &TaskId, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = task.clone();
    lifecycle::square(
        "copy-pull-request",
        AppIcon::CopyAsText,
        tr("ui.pr.title"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| open(this, &task, window, cx)))
}

/// The same beside the answers of a review.
pub fn copy_icon(task: &TaskId, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = task.clone();
    icon_button(
        "copy-pull-request",
        AppIcon::CopyAsText,
        tr("ui.pr.title"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| open(this, &task, window, cx)))
}

fn text_box(text: &Description, tall: Pixels) -> Stateful<Div> {
    let mut column = div()
        .id("pull-request-text")
        .flex()
        .flex_col()
        .gap_3()
        .px(px(18.))
        .py_4()
        .max_h(tall)
        .overflow_y_scroll()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .child(
            div()
                .flex_none()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(text.title.clone()),
        )
        .children(text.now.clone().map(|now| div().flex_none().child(now)));
    for part in &text.parts {
        let lines = part.lines.iter().map(|line| {
            let dot = div()
                .flex_none()
                .size(px(5.))
                .mt(px(8.))
                .rounded_full()
                .bg(c(theme::TEXT_STRONG_MUTED));
            div()
                .flex()
                .gap(px(9.))
                .child(dot)
                .child(div().flex_1().min_w_0().child(line.clone()))
        });
        column = column.child(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(part.heading.clone()),
                )
                .children(lines),
        );
    }
    column
}

fn inside(known: &Known) -> Div {
    let facts = known.inside().into_iter().map(|(sign, text)| {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(icon(sign, ICON_SMALL))
            .child(text)
    });
    let small = |text: SharedString| muted(text).text_size(theme::text_meta());
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(small(tr("ui.pr.inside")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .children(facts),
        )
        .child(small(tr("ui.pr.not_inside")))
}

fn language_button(shell: &Shell, chosen: &str, cx: &mut Context<Shell>) -> Div {
    let languages = pull_request::languages();
    let name = languages.iter().find(|(code, _)| code == chosen);
    let name = name.map_or(chosen, |(_, name)| name).to_owned();
    let open = shell.open_menu == Some(Menu::PullRequestLanguage);
    let button = with_tooltip(
        button_with_icon(
            "pull-request-language",
            AppIcon::Language,
            name,
            BtnKind::Secondary,
        )
        .child(icon(AppIcon::ChevronDown, ICON_SMALL))
        .aria_expanded(open)
        .on_click(cx.listener(|this, _, _, cx| toggle(this, Menu::PullRequestLanguage, cx))),
        tr("ui.pr.language"),
    );
    let menu = open.then(|| {
        let mut list = menu_box("pull-request-languages")
            .w(px(180.))
            .aria_label(tr("ui.pr.language"));
        for (ix, (code, name)) in languages.into_iter().enumerate() {
            list = list.child(language_line(ix, code == chosen, code, name, cx));
        }
        div()
            .absolute()
            .right_0()
            .top(px(SMALL + 6.))
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(list),
            ))
    });
    div().relative().flex_none().child(button).children(menu)
}

fn language_line(
    ix: usize,
    on: bool,
    code: String,
    name: String,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let line = div()
        .id(("pull-request-language-line", ix))
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .h(px(36.))
        .px_3()
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(name.clone())
        .text_size(theme::text_secondary())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(div().flex_1().child(name))
        .children(on.then(|| icon(AppIcon::Check, ICON_SMALL)));
    focusable(line).on_click(cx.listener(move |this, _, window, cx| {
        this.open_menu = None;
        let changed = this.pull_request.as_mut().filter(|d| d.language != code);
        if let Some(dialog) = changed {
            dialog.language.clone_from(&code);
            prefs::set_pull_request_language(&dialog.project, &code);
            write(this, false, window, cx);
        }
        cx.notify();
    }))
}

/// Who wrote the text, and how to have it written again when that failed.
fn author_line(draft: &Draft, cx: &mut Context<Shell>) -> Div {
    let words = muted(draft.author_words())
        .min_w_0()
        .text_size(theme::text_meta());
    let line = div().flex().flex_1().min_w_0().items_center().gap_2();
    match draft.author {
        Author::Writing => line.child(spinner("pull-request-writing")).child(words),
        Author::Failed => line.child(words).child(
            button("pull-request-retry", tr("ui.pr.retry"), BtnKind::Secondary)
                .on_click(cx.listener(|this, _, window, cx| retry(this, window, cx))),
        ),
        Author::Concierge | Author::Kept => line.child(words),
    }
}

pub fn render(shell: &Shell, window: &Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.pull_request.as_ref()?;
    let draft = &dialog.draft;
    let text = draft.describe(&dialog.known, &dialog.language);
    let copied = text.markdown();
    let (sign, label) = if draft.copied {
        (AppIcon::Check, tr("ui.pr.copied"))
    } else {
        (AppIcon::Copy, tr("ui.pr.copy"))
    };
    let copy = button_with_icon("pull-request-copy", sign, label, BtnKind::Primary).on_click(
        cx.listener(move |this, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            if let Some(dialog) = &mut this.pull_request {
                dialog.draft.copy();
            }
            cx.notify();
        }),
    );
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.pr.title")),
        )
        .child(
            icon_button(
                "pull-request-rewrite",
                AppIcon::Relaunch,
                tr("ui.pr.rewrite"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| write(this, true, window, cx))),
        )
        .child(
            dialog_close("pull-request-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.pull_request = None;
                cx.notify();
            })),
        );
    let foot = div()
        .flex()
        .items_center()
        .gap_2()
        .child(author_line(draft, cx))
        .child(language_button(shell, &dialog.language, cx))
        .child(copy);
    let tall = (window.viewport_size().height - px(AROUND)).max(px(120.));
    let panel = modal_panel(720.)
        .px(px(22.))
        .py(px(18.))
        .gap(px(14.))
        .child(head)
        .child(text_box(&text, tall))
        .child(inside(&dialog.known))
        .child(foot);
    Some(modal("pull-request", panel))
}

/// `--screen pull-request…`: written, while it is being written, when that failed, and when writing
/// it again failed.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let task = TaskId::from("t-webhook");
    shell.open_task(&task, window, cx);
    if name == "pull-request" {
        return open(shell, &task, window, cx);
    }
    show(shell, &task);
    read_logbook(shell, window, cx);
    let written = (name == "pull-request-kept")
        .then(|| shell.pull_request.as_ref().map(|d| d.language.clone()))
        .flatten()
        .and_then(|language| {
            let client = &shell.store.at(&task).client;
            client.pull_request_text(&task, &language, false).ok()
        });
    if let Some(dialog) = shell.pull_request.as_mut()
        && name != "pull-request-writing"
    {
        if written.is_some() {
            let asked = dialog.draft.ask(&dialog.language, false);
            dialog.draft.answer(&asked, written);
        }
        let asked = dialog.draft.ask(&dialog.language, true);
        dialog.draft.answer(&asked, None);
    }
    cx.notify();
}
