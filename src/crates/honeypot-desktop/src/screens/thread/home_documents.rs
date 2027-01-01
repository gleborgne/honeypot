//! In the column of the first page: the documents of the task in one line each, the files an agent
//! wrote and did not publish, and the notes the human keeps for themselves.

use gpui_kit::*;
use jiff::Timestamp;

use super::home_state::{self, Key, Part};
use super::side_rows::{self, Said};
use super::{document_page, open_tab, reload};
use crate::app::Shell;
use crate::screens::cut_notice;
use honeypot_client::board::DocumentSummary;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{document_line, note_place, summary_document};

/// `None` without a document nor a file left out.
pub(super) fn section(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    // The last report has its own card.
    let report = summary_document(&shell.thread.documents).map(|d| &d.name);
    let documents = shell.thread.documents.iter();
    let documents: Vec<_> = documents.filter(|d| Some(&d.name) != report).collect();
    let left = orphans(shell, cx);
    if documents.is_empty() && left.is_none() {
        return None;
    }
    let title = match report {
        Some(_) => "ui.report.others",
        None => "ui.thread.documents",
    };
    let lines: Vec<_> = documents.into_iter().map(|d| line(d, cx)).collect();
    let heading = side_rows::heading(tr(title), "", Vec::new());
    Some(side_rows::section(heading).children(lines).children(left))
}

fn line(document: &DocumentSummary, cx: &mut Context<Shell>) -> Stateful<Div> {
    let told = document_line(document, Timestamp::now());
    let said = Said {
        title: told.title.into(),
        note: Some(told.note.into()),
        when: told.when.into(),
        ..Said::default()
    };
    let name = document.name.clone();
    side_rows::opening(
        SharedString::from(format!("document-{name}")),
        icon_colored(AppIcon::FileRead, ICON, theme::TEXT_SUBTLE),
        said,
        cx,
        move |shell, _, cx| open_tab(shell, Tab::Document(name.clone()), cx),
    )
}

/// "2 files written but not published. Publish in the task?"
fn orphans(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let home = shell.thread.home();
    let published = home.published.clone().map(|name| {
        let known = (shell.thread.documents.iter()).find(|d| d.name == name);
        let title = known.map_or(name.clone(), |d| d.title.clone());
        let see = low(button("orphan-see", tr("ui.home.see"), BtnKind::Secondary)).on_click(
            cx.listener(move |this, _, _, cx| {
                open_tab(this, Tab::Document(name.clone()), cx);
            }),
        );
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::Check, ICON, theme::SUCCESS))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(trf("ui.home.orphans.published", &[("file", title)])),
            )
            .child(see)
    });
    if home.orphans.is_empty() {
        return published.map(|line| line.mt_2());
    }
    let paths = home.orphans.clone();
    let files: Vec<_> = paths.iter().map(|path| orphan(shell, path, cx)).collect();
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .mt_2()
            .px(px(14.))
            .py(px(12.))
            .rounded(theme::radius())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .children(published)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(trn("ui.home.orphans", paths.len()))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("ui.home.orphans.ask")),
                    ),
            )
            .children(files),
    )
}

fn orphan(shell: &Shell, path: &str, cx: &mut Context<Shell>) -> Div {
    let key = Key::Orphan(path.to_owned());
    let row = div()
        .flex()
        .flex_col()
        .gap_1()
        .children(home_state::failed_line(shell, &key));
    let name = div()
        .flex_1()
        .min_w(px(120.))
        .truncate()
        .font_family(theme::mono())
        .text_size(theme::text_secondary())
        .child(path.to_owned());
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_1p5()
        .gap_y_1()
        .child(name);
    if shell.thread.home().is_busy(&key) {
        return row.child(line.child(home_state::busy_line(
            SharedString::from(format!("orphan-busy-{path}")),
            tr("ui.home.orphans.publishing"),
        )));
    }
    let cut = cut_notice::open_is_quiet(shell);
    let publish = low(button(
        SharedString::from(format!("orphan-publish-{path}")),
        tr("ui.home.orphans.publish"),
        BtnKind::Secondary,
    ));
    let (file, asked) = (path.to_owned(), key.clone());
    let publish = cut_notice::writing(publish, cut, cx, move |shell, window, cx| {
        let file = file.clone();
        home_state::ask(
            shell,
            asked.clone(),
            window,
            cx,
            move |client, task| client.publish_orphan(task, None, &file),
            |shell, task, published, _, _| {
                if let Some(home) = shell.thread.home_of(task) {
                    home.published = Some(published.name);
                }
                reload(shell);
            },
        );
    });
    let ignore = icon_button_lines(
        SharedString::from(format!("orphan-ignore-{path}")),
        AppIcon::Close,
        if cut {
            cut_notice::named(tr("ui.home.orphans.ignore"), true)
        } else {
            vec![
                tr("ui.home.orphans.ignore"),
                tr("ui.home.orphans.ignore_tip"),
            ]
        },
        IconBtnKind::Ghost,
    );
    let file = path.to_owned();
    let ignore = cut_notice::writing_icon(ignore, cut, cx, move |shell, window, cx| {
        let file = file.clone();
        home_state::ask(
            shell,
            key.clone(),
            window,
            cx,
            move |client, task| client.ignore_orphan(task, None, &file),
            |shell, _, _, _, _| reload(shell),
        );
    });
    row.child(line.child(publish).child(ignore))
}

/// What the human wrote for themselves while reading. Folded; `None` without one.
pub(super) fn private_notes(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let home = shell.thread.home();
    if home.private.is_empty() {
        return None;
    }
    let count = home.private.len().to_string();
    let head = side_rows::fold(
        shell,
        Part::Notes,
        tr("ui.home.notes"),
        Some(count.into()),
        cx,
    )
    .font_weight(FontWeight::SEMIBOLD);
    let list = div().flex().flex_col().child(head);
    let unfolds = |notes: Option<Div>| {
        (shell.veils).unfolding("private-notes-unfold", theme::SURFACE_SOFT, notes)
    };
    if !home.open.contains(&Part::Notes) {
        return Some(list.child(unfolds(None)));
    }
    let cut = cut_notice::open_is_quiet(shell);
    let now = Timestamp::now();
    let notes: Vec<_> =
        home.private
            .iter()
            .map(|note| {
                let key = Key::Note(note.id.clone());
                let busy = home.is_busy(&key);
                let delete = icon_button_lines(
                    SharedString::from(format!("note-delete-{}", note.id)),
                    AppIcon::Trash,
                    cut_notice::named(tr("ui.home.notes.delete"), cut),
                    IconBtnKind::Danger,
                );
                let (id, asked) = (note.id.clone(), key.clone());
                let delete = cut_notice::writing_icon(delete, cut || busy, cx, {
                    move |shell, window, cx| {
                        let id = id.clone();
                        home_state::ask(
                            shell,
                            asked.clone(),
                            window,
                            cx,
                            move |client, task| client.delete_private_note(task, &id),
                            |shell, _, _, _, _| reload(shell),
                        );
                    }
                });
                let place = note_place(note, &shell.thread.documents, now);
                let meta = div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE));
                let (name, version) = (note.document.clone(), note.version);
                let meta = meta.flex().child(
                    focusable(
                        div()
                            .id(SharedString::from(format!("note-place-{}", note.id)))
                            .min_w_0()
                            .underline()
                            .cursor_pointer()
                            .role(Role::Link)
                            .aria_label(place.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                document_page::open_at(this, &name, version, cx);
                            })),
                    )
                    .child(place),
                );
                let quote = Some(note.quote.clone()).filter(|quote| !quote.trim().is_empty());
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .pl(px(26.))
                    .py_1()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .children(quote.map(|quote| {
                                div()
                                    .pl_2()
                                    .border_l_2()
                                    .border_color(c(theme::BORDER_STRONG))
                                    .text_color(c(theme::TEXT_SUBTLE))
                                    .line_clamp(2)
                                    .text_ellipsis()
                                    .child(quote)
                            }))
                            .children((!note.text.trim().is_empty()).then(|| {
                                selectable(format!("private-{}", note.id), note.text.clone())
                            }))
                            .child(meta)
                            .children(home_state::failed_line(shell, &key)),
                    )
                    .child(delete)
            })
            .collect();
    let only_you = muted(tr("ui.home.notes.only_you")).pl(px(26.));
    let notes = div().flex().flex_col().child(only_you).children(notes);
    Some(list.child(unfolds(Some(notes))))
}
