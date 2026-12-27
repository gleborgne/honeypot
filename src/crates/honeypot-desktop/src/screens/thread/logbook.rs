//! The logbook of the task: a card for each batch of work between the messages, and their index in
//! the column. The latest card is open, the others take one line.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::batch::BatchId;

use super::drawers::Drawer;
use super::home_state::{self, Key};
use super::side_rows::{self, Said};
use super::{logbook_edit, open_tab, reload};
use crate::app::Shell;
use crate::prefs;
use crate::screens::cut_notice;
use honeypot_client::concierge::ConciergeView;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{
    BatchCard, BatchFact, CardRow, CurrentBatch, Folded, LogbookView, Opens, Part, RowLine, file_in,
};

/// The width of the names at the left of a card.
const LABEL: f32 = 86.;

/// Opens what a fact talks about.
fn open_fact(shell: &mut Shell, opens: &Opens, window: &mut Window, cx: &mut Context<Shell>) {
    match opens {
        // The changes are those of the task: nothing keeps the ones of a batch alone.
        Opens::BatchFiles(_) | Opens::TaskFiles => open_changes(cx),
        Opens::File(path) => match file_in(&shell.thread.places, path) {
            Some((place, path)) => open_tab(shell, Tab::File { place, path }, cx),
            None => open_changes(cx),
        },
        Opens::Document { name, .. } | Opens::Items { document: name } => {
            open_tab(shell, Tab::Document(name.clone()), cx);
        }
        Opens::Points(numbers) => super::home_points::show(shell, numbers, window, cx),
    }
}

/// The changed files, in the column of the task.
pub(in crate::screens) fn open_changes(cx: &mut Context<Shell>) {
    prefs::set_column_folded(false);
    Drawer::Git.open();
    cx.notify();
}

/// The facts HoneyPot saw, one element each: a link when it opens something.
pub(super) fn facts(id: &str, facts: &[BatchFact], cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let one = |(n, fact): (usize, &BatchFact)| {
        let (sign, color) = match (&fact.opens, fact.passed) {
            (_, Some(false)) => (AppIcon::CircleX, theme::DANGER),
            (_, Some(true)) | (None, _) => (AppIcon::CircleCheck, theme::TEXT_SUBTLE),
            (Some(Opens::BatchFiles(_) | Opens::TaskFiles), _) => {
                (AppIcon::FileWrite, theme::TEXT_SUBTLE)
            }
            (Some(Opens::Document { .. } | Opens::File(_)), _) => {
                (AppIcon::FileRead, theme::TEXT_SUBTLE)
            }
            (Some(Opens::Points(_) | Opens::Items { .. }), _) => {
                (AppIcon::Points, theme::TEXT_SUBTLE)
            }
        };
        let row = div()
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(
                div()
                    .flex_none()
                    .child(icon_colored(sign, ICON_SMALL, color)),
            );
        let text = SharedString::from(fact.text.clone());
        let Some(opens) = fact.opens.clone() else {
            return row.child(div().min_w_0().child(text)).into_any_element();
        };
        let link = div()
            .id(SharedString::from(format!("fact-{id}-{n}")))
            .min_w_0()
            .rounded(theme::radius_tiny())
            .cursor_pointer()
            .underline()
            .role(Role::Link)
            .aria_label(text.clone())
            .hover(|s| s.text_color(c(theme::TEXT)))
            .on_click(cx.listener(move |this, _, window, cx| open_fact(this, &opens, window, cx)));
        row.child(focusable(link).child(text)).into_any_element()
    };
    facts.iter().enumerate().map(one).collect()
}

/// Shows the card of a batch in the conversation, open.
pub(super) fn reveal(shell: &mut Shell, batch: Option<&BatchId>, cx: &mut Context<Shell>) {
    super::show_talk(shell, cx);
    match batch {
        Some(batch) => {
            let home = shell.thread.home_mut();
            home.folds.insert(batch.clone(), true);
            home.reveal = Some(batch.clone());
            shell.thread.page_mut(&Tab::Home).show_all = true;
        }
        // The batch in progress is at the end.
        None => shell.thread.page(&Tab::Home).scroll.scroll_to_bottom(),
    }
    cx.notify();
}

/// Tells the conversation where the card is, for the one to bring on screen.
fn spot(shell: &Shell, batch: &BatchId, cx: &mut Context<Shell>) -> Option<AnyElement> {
    shell
        .thread
        .home()
        .reveal
        .as_ref()
        .filter(|r| *r == batch)?;
    let scroll = shell.thread.page(&Tab::Home).scroll.clone();
    let weak = cx.entity().downgrade();
    let found = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        window.defer(cx, move |_, cx| {
            let mut to = scroll.offset();
            to.y -= bounds.top() - scroll.bounds().top() - px(16.);
            to.y = to.y.min(px(0.)).max(-scroll.max_offset().y);
            scroll.set_offset(to);
            let _ = weak.update(cx, |shell, cx| {
                shell.thread.home_mut().reveal = None;
                cx.notify();
            });
        });
    };
    let mark = canvas(found, |_, (), _, _| {});
    Some(mark.absolute().size_full().into_any_element())
}

/// The card of one batch. `latest`: the last one, which is open and says why it has no text.
pub(super) fn card(
    shell: &mut Shell,
    book: &LogbookView,
    at: usize,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let Some(card) = book.cards.get(at) else {
        return div().into_any_element();
    };
    let latest = at + 1 == book.cards.len();
    let home = shell.thread.home();
    let open = (home.folds.get(&card.batch).copied()).unwrap_or(card.open);
    let editing = home.edits.contains_key(&card.batch);
    let spot = spot(shell, &card.batch, cx);
    if let Some(folded) = card.folded.as_ref().filter(|_| !open && !editing) {
        return self::folded(card, folded, cx)
            .children(spot)
            .into_any_element();
    }
    let id = card.batch.to_string();
    let body = if editing {
        logbook_edit::form(shell, card, cx).into_any_element()
    } else {
        text(shell, book, card, latest, cx).into_any_element()
    };
    let facts = facts(&id, &card.facts, cx);
    let foot = (!facts.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_4()
            .gap_y_1()
            .px_4()
            .py(px(9.))
            .bg(c(theme::SURFACE_SOFT))
            .border_t_1()
            .border_color(c(theme::BORDER))
            .children(facts)
    });
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .overflow_hidden()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(head(shell, card, editing, cx))
        .child(body)
        .children(foot)
        .children(spot)
        .into_any_element()
}

fn fold(shell: &mut Shell, batch: &BatchId, open: bool, cx: &mut Context<Shell>) {
    shell.thread.home_mut().folds.insert(batch.clone(), open);
    cx.notify();
}

fn folded(card: &BatchCard, folded: &Folded, cx: &mut Context<Shell>) -> Stateful<Div> {
    let batch = card.batch.clone();
    let mut said = folded.text.clone();
    if let Some(author) = &folded.author {
        said = format!("{said} {author}");
    }
    let line = div()
        .id(SharedString::from(format!("batch-{}", card.batch)))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.))
        .w_full()
        .min_w_0()
        .pl_4()
        .pr(px(12.))
        .py(px(10.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("{}. {said}", card.title))
        .aria_expanded(false)
        .hover(|s| s.border_color(c(theme::PANE_LINE)))
        .on_click(cx.listener(move |this, _, _, cx| fold(this, &batch, true, cx)));
    with_tooltip(focusable(line), tr("ui.logbook.unfold"))
        .child(icon_colored(AppIcon::ChevronRight, ICON, theme::TEXT_SUBTLE).flex_none())
        .child(
            div()
                .flex_shrink_0()
                .max_w(relative(0.55))
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.title.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(said),
        )
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(card.took.clone()),
        )
}

fn head(shell: &Shell, card: &BatchCard, editing: bool, cx: &mut Context<Shell>) -> Div {
    let title = div()
        .flex_1()
        .min_w_0()
        .font_weight(FontWeight::SEMIBOLD)
        .child(card.title.clone());
    let when = if editing { &card.took } else { &card.when };
    let row = div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(48.))
        .py(px(8.))
        .pl_4()
        .pr(px(10.));
    let meta = div()
        .flex_none()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(when.clone());
    if editing {
        return row.child(title).child(meta.pr_1p5());
    }
    let batch = card.batch.clone();
    let title = with_tooltip(
        focusable(
            title
                .id(SharedString::from(format!("fold-{batch}")))
                .rounded(theme::radius_tiny())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(card.title.clone())
                .aria_expanded(true)
                .on_click(cx.listener(move |this, _, _, cx| fold(this, &batch, false, cx))),
        ),
        tr("ui.logbook.fold"),
    );
    row.child(title).child(meta).child(tools(shell, card, cx))
}

/// "Correct" and "Write it again".
fn tools(shell: &Shell, card: &BatchCard, cx: &mut Context<Shell>) -> Div {
    let cut = cut_notice::open_is_quiet(shell);
    let home = shell.thread.home();
    let busy = card.writing.is_some() || home.is_busy(&Key::Redo(card.batch.clone()));
    let batch = card.batch.clone();
    let write = icon_button_lines(
        SharedString::from(format!("note-write-{batch}")),
        AppIcon::Edit,
        cut_notice::named(card.tools.write.clone().into(), cut),
        IconBtnKind::Ghost,
    );
    let write = cut_notice::writing_icon(write, cut || busy, cx, move |shell, window, cx| {
        logbook_edit::open(shell, &batch, window, cx);
    });
    let redo = card.tools.redo.clone().filter(|_| !busy).map(|label| {
        let batch = card.batch.clone();
        let asks = card.tools.confirm_redo.is_some();
        icon_button(
            SharedString::from(format!("note-redo-{batch}")),
            AppIcon::Refresh,
            label,
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            if asks {
                this.thread.home_mut().confirm = Some(batch.clone());
                cx.notify();
            } else {
                redo(this, &batch, false, window, cx);
            }
        }))
    });
    div()
        .flex()
        .flex_none()
        .gap_0p5()
        .child(write)
        .children(redo)
}

fn redo(
    shell: &mut Shell,
    batch: &BatchId,
    force: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.thread.home_mut().confirm = None;
    let asked = batch.clone();
    home_state::ask(
        shell,
        Key::Redo(batch.clone()),
        window,
        cx,
        move |client, task| client.redo_note(task, &asked, force),
        |shell, _, _, _, _| reload(shell),
    );
}

/// One name at the left, what it says at its right.
pub(super) fn labelled(name: impl Into<SharedString>, strong: bool, content: Div) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(14.))
        .w_full()
        .child(
            div()
                .flex_none()
                .w(px(LABEL))
                .text_color(c(if strong {
                    theme::TEXT
                } else {
                    theme::TEXT_SUBTLE
                }))
                .when(strong, |s| s.font_weight(FontWeight::SEMIBOLD))
                .child(name.into()),
        )
        .child(content.flex_1().min_w_0())
}

pub(super) fn body() -> Div {
    div().flex().flex_col().gap_2().px_4().pb(px(14.))
}

fn text(
    shell: &Shell,
    book: &LogbookView,
    card: &BatchCard,
    latest: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let stopped = card.stopped.clone().map(|why| {
        div()
            .flex()
            .items_start()
            .gap_2()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().flex_none().mt(px(2.)).child(icon_colored(
                AppIcon::Pause,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )))
            .child(div().min_w_0().child(why))
    });
    let rows = card.rows.iter().enumerate().map(|(n, row)| {
        let lines = div().flex().flex_col().gap_1().children(
            (row.lines.iter().enumerate())
                .map(|(at, line)| row_line(&format!("note-{}-{n}-{at}", card.batch), line)),
        );
        labelled(row.label.clone(), row.part == Part::Decide, lines)
    });
    let quoted = card.rows.iter().any(|row: &CardRow| row.part == Part::Said);
    let why = (latest && quoted)
        .then(|| no_text(shell, book, cx))
        .flatten()
        .map(|why| labelled("", false, why));
    let redo = Key::Redo(card.batch.clone());
    let busy = shell.thread.home().is_busy(&redo);
    let author = match &card.writing {
        Some(words) => writing(shell, card, words.clone().into()),
        None if busy => writing(shell, card, tr("ui.logbook.writing")),
        None => div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(card.author.clone()),
    };
    body()
        .children(stopped)
        .children(rows)
        .child(labelled("", false, author))
        .children(home_state::failed_line(shell, &redo).map(|why| labelled("", false, why)))
        .children(confirm(shell, card, cx).map(|ask| labelled("", false, ask)))
        .children(why)
}

fn writing(shell: &Shell, card: &BatchCard, words: SharedString) -> Div {
    if cut_notice::open_is_quiet(shell) {
        return muted(words);
    }
    home_state::busy_line(SharedString::from(format!("writing-{}", card.batch)), words)
}

pub(super) fn row_line(id: &str, line: &RowLine) -> Div {
    let meta = line.when.clone().map(|when| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(when)
    });
    div()
        .flex()
        .flex_col()
        .child(selectable(id.to_owned(), line.text.clone()))
        .children(line.answer.clone().map(|answer| {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(selectable(format!("{id}-answer"), answer))
        }))
        .children(meta)
}

/// Writing it again would lose the words of the human: asked first.
fn confirm(shell: &Shell, card: &BatchCard, cx: &mut Context<Shell>) -> Option<Div> {
    let asked = shell.thread.home().confirm.as_ref() == Some(&card.batch);
    let words = card.tools.confirm_redo.as_ref().filter(|_| asked)?;
    let batch = card.batch.clone();
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pt_1()
            .child(div().child(words.text.clone()))
            .child(
                low(button("redo-force", words.redo.clone(), BtnKind::Secondary)).on_click(
                    cx.listener(move |this, _, window, cx| {
                        redo(this, &batch, true, window, cx);
                    }),
                ),
            )
            .child(
                low(button("redo-keep", words.keep.clone(), BtnKind::Ghost)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.thread.home_mut().confirm = None;
                        cx.notify();
                    },
                )),
            ),
    )
}

/// Why the concierge writes nothing now; when it is off, the button that turns it on.
fn no_text(shell: &Shell, book: &LogbookView, cx: &mut Context<Shell>) -> Option<Div> {
    if let Some(why) = &book.unavailable {
        return Some(muted(why.clone()));
    }
    let off = shell.thread.home().book.note_unavailable.as_deref() == Some("off");
    if !off {
        return None;
    }
    let line = div().flex().flex_col().gap_1p5().min_w_0();
    if shell.thread.home().is_busy(&Key::Concierge) {
        return Some(line.child(home_state::busy_line(
            "concierge-turning",
            tr("ui.logbook.turning_on"),
        )));
    }
    let on = low(button_with_icon(
        "concierge-on",
        AppIcon::Concierge,
        tr("ui.logbook.turn_on"),
        BtnKind::Secondary,
    ));
    let cut = cut_notice::open_is_quiet(shell);
    Some(
        line.child(muted(tr("ui.logbook.off")))
            .children(home_state::failed_line(shell, &Key::Concierge))
            .child(
                div()
                    .flex()
                    .child(cut_notice::writing(on, cut, cx, turn_on)),
            ),
    )
}

fn turn_on(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    home_state::ask(
        shell,
        Key::Concierge,
        window,
        cx,
        |client, _| -> honeypot_client::ClientResult<Option<ConciergeView>> {
            let mut settings = client.concierge_settings()?;
            settings.enabled = true;
            client.save_concierge_settings(settings)?;
            client.concierge()
        },
        |shell, _, view, _, _| {
            shell.store.concierge = view;
            reload(shell);
        },
    );
}

/// The batch at work, in one line.
pub(super) fn current(now: &CurrentBatch) -> Div {
    let sign = if now.turns {
        div()
            .text_color(c(theme::RUNNING))
            .child(spinner("batch-now"))
            .into_any_element()
    } else {
        icon_colored(AppIcon::Doing, ICON, theme::TEXT_SUBTLE).into_any_element()
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_w_0()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(div().flex_none().child(sign))
        .child(div().min_w_0().child(now.text.clone()))
}

/// Under the logbook alone: brings back the whole conversation.
pub(super) fn whole_talk(cx: &mut Context<Shell>) -> Div {
    div().flex().justify_center().child(
        low(button(
            "logbook-all",
            tr("ui.logbook.all"),
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(|this, _, _, cx| only(this, cx))),
    )
}

fn only(shell: &mut Shell, cx: &mut Context<Shell>) {
    let home = shell.thread.home_mut();
    home.only = !home.only;
    super::show_talk(shell, cx);
    shell.thread.page(&Tab::Home).scroll.scroll_to_bottom();
    cx.notify();
}

/// The index in the column, latest first. Nothing before the first batch ends.
pub(super) fn index(shell: &Shell, book: &LogbookView, cx: &mut Context<Shell>) -> Option<Div> {
    if book.index.is_empty() {
        return None;
    }
    let alone = shell.thread.home().only;
    let filter = (!book.cards.is_empty()).then(|| {
        let label = if alone {
            "ui.logbook.all"
        } else {
            "ui.logbook.only"
        };
        icon_button(
            "logbook-only",
            AppIcon::OnlyLogbook,
            tr(label),
            IconBtnKind::Ghost,
        )
        .when(alone, |s| {
            s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
        })
        .aria_selected(alone)
        .on_click(cx.listener(|this, _, _, cx| only(this, cx)))
        .into_any_element()
    });
    let quoted = book
        .cards
        .last()
        .is_some_and(|card| card.rows.iter().any(|row| row.part == Part::Said));
    let turns = book.current.as_ref().is_some_and(|now| now.turns);
    let folds = &shell.thread.home().folds;
    let lines: Vec<_> = (book.index.iter().enumerate().rev())
        .map(|(n, line)| {
            let sign = match &line.batch {
                Some(_) => icon_colored(AppIcon::Check, ICON, theme::SUCCESS).into_any_element(),
                None if turns => div()
                    .text_color(c(theme::RUNNING))
                    .child(spinner("index-now"))
                    .into_any_element(),
                None => icon_colored(AppIcon::Doing, ICON, theme::TEXT_SUBTLE).into_any_element(),
            };
            let card = book
                .cards
                .iter()
                .find(|c| Some(&c.batch) == line.batch.as_ref());
            let open = card.is_some_and(|c| folds.get(&c.batch).copied().unwrap_or(c.open));
            let batch = line.batch.clone();
            let said = Said {
                title: line.text.clone().into(),
                when: line.took.clone().unwrap_or_default().into(),
                ..Said::default()
            };
            side_rows::opening(
                SharedString::from(format!("index-{n}")),
                sign,
                said,
                cx,
                move |shell, _, cx| reveal(shell, batch.as_ref(), cx),
            )
            .when(open, |s| s.bg(c(theme::SURFACE_MUTED)))
        })
        .collect();
    let heading = side_rows::heading(tr("ui.logbook.name"), "", filter.into_iter().collect());
    Some(
        side_rows::section(heading)
            .children(lines)
            .children(book.more.clone().map(muted))
            // Said in the card when it only has the words of the agent.
            .children((!quoted).then(|| no_text(shell, book, cx)).flatten()),
    )
}
