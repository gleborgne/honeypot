//! The right side of the guided review: the code of the open request, of a part of the rest, or
//! all of it. Read away from the window thread, and kept: going back to a request shows it at once.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::*;
use honeypot_core::review_guide::RequestCode;

use super::super::diff_view::{self, DiffView};
use super::foot::notice;
use super::screen::{Shown, small_words};
use super::{Guided, change, decide, reads, show_whole};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::review::{self as view, Answering, CodeBlock, Reads, Refusal, Review, beside};
use honeypot_view::review_places::Changes;

/// What the code of the choice is, now.
enum Ready {
    Yes,
    No,
    Failed(Refusal),
}

pub(super) fn render(
    shell: &mut Shell,
    shown: &Shown,
    room: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let pane = div()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE));
    let Some(old) = shell.review.review.clone() else {
        return pane;
    };
    let Some(code) = &shown.code else {
        show_run(shell, &old);
        return pane.child(diff_view::pane(shell, &old, room, cx));
    };
    let bar = head(code, cx);
    let whole = code.scopes.iter().position(|scope| scope.selected);
    let shows = (code.title.clone(), whole);
    let veils = shell.veils.clone();
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .children(bands(code));
    let body = lines(shell, code, &old, body, room, window, cx);
    pane.child(bar)
        .child(veils.turning("review-code", shows, theme::SURFACE, body))
}

/// The code itself, under what the human has to know first.
fn lines(
    shell: &mut Shell,
    code: &CodeBlock,
    old: &ReviewView,
    pane: Div,
    room: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    match settle(shell, code, old, window, cx) {
        Ready::Failed(refusal) => {
            let buttons: Vec<_> = (refusal.buttons.iter().enumerate())
                .map(|(n, one)| {
                    let way = one.way;
                    let made = button(("review-code", n), one.label.clone(), BtnKind::Secondary);
                    low(made).on_click(cx.listener(move |shell, _, window, cx| {
                        decide::go(shell, way, Answering::Diff, window, cx);
                    }))
                })
                .collect();
            pane.child(div().p_5().child(notice(refusal.text, buttons)))
        }
        Ready::No => pane.child(
            div()
                .p_5()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(loader()),
        ),
        Ready::Yes => match &code.reads {
            Reads::Run => pane.child(diff_view::pane(shell, old, room, cx)),
            Reads::Nothing => pane,
            Reads::Requests(_) | Reads::Files(_) => {
                seen_after(shell, code, window, cx);
                pane.child(diff_view::code(shell, room, cx))
            }
        },
    }
}

/// Only when it lasts: most of the time the code is there before the eye.
fn loader() -> impl IntoElement {
    div()
        .size(px(ICON))
        .child(spinner("review-code-wait"))
        .with_animation(
            "review-code-late",
            Animation::new(Duration::from_millis(600)),
            |loader, done| loader.opacity(if done < 0.5 { 0. } else { 1. }),
        )
}

fn head(code: &CodeBlock, cx: &mut Context<Shell>) -> Div {
    let scopes: Vec<_> = (code.scopes.iter())
        .map(|scope| {
            let whole = scope.whole;
            let made = div()
                .id(SharedString::from(format!("review-scope-{whole}")))
                .px_3()
                .py_1()
                .rounded(theme::radius_small())
                .border_1()
                .text_size(theme::text_secondary())
                .role(Role::Tab)
                .aria_label(scope.label.clone())
                .aria_selected(scope.selected)
                .child(scope.label.clone());
            if scope.selected {
                return made
                    .border_color(c(theme::BORDER))
                    .bg(c(theme::SURFACE))
                    .font_weight(FontWeight::SEMIBOLD);
            }
            focusable(made)
                .border_color(transparent_black())
                .text_color(c(theme::TEXT_SUBTLE))
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(cx.listener(move |shell, _, _, cx| show_whole(shell, whole, cx)))
        })
        .collect();
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_2()
        .min_h(px(56.))
        .px_5()
        .py(px(10.))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(super::super::heading(code.title.clone()))
        .child(
            div()
                .flex_1()
                .min_w(px(120.))
                .children(code.summary.clone().map(small_words)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .p(px(3.))
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_MUTED))
                .children(scopes),
        )
}

/// What the human has to know before reading: code of two points, code that is lost.
fn bands(code: &CodeBlock) -> Vec<Div> {
    let mixed = (code.mixed.iter()).map(|text| (AppIcon::Compare, text.clone()));
    let notes = (code.notes.iter()).map(|text| (AppIcon::Info, text.clone()));
    let band = |(icon, text): (AppIcon, String)| {
        div()
            .flex()
            .flex_none()
            .gap_2()
            .px_5()
            .py(px(9.))
            .bg(c(theme::SURFACE_SOFT))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .text_size(theme::text_secondary())
            .child(div().flex_none().pt(px(3.)).child(icon_colored(
                icon,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )))
            .child(div().flex_1().min_w_0().child(text))
    };
    mixed.chain(notes).map(band).collect()
}

/// Puts other code on screen. Code that was read before comes back where the human left it.
fn swap(shell: &mut Shell, reads: Reads, put: impl FnOnce(&mut DiffView)) {
    let pane = &mut shell.review.changes;
    let left = pane.place();
    put(pane);
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    if let Some(old) = open.shown.replace(reads.clone()) {
        open.places.retain(|(of, _)| *of != old);
        open.places.push((old, left));
    }
    if let Some((_, place)) = open.places.iter().find(|(of, _)| *of == reads) {
        pane.go_back(*place);
    }
}

fn show_run(shell: &mut Shell, old: &ReviewView) {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return;
    };
    if open.shown == Some(Reads::Run) {
        return;
    }
    shell.review.changes.one_column = false;
    swap(shell, Reads::Run, |changes| {
        changes.set(Some(old));
    });
    shell.review.place_notes();
}

/// All the code, now: a comment of the list is about to be shown in it. Gives whether it is in
/// two columns, `split` without a guide.
pub(in crate::screens::review) fn whole(shell: &mut Shell, split: bool) -> bool {
    let Some(open) = shell.review.guided.open.as_mut() else {
        return split;
    };
    open.writing.whole = true;
    if let Some(old) = shell.review.review.clone() {
        show_run(shell, &old);
    }
    shell.review.changes.is_split()
}

/// Puts the code of the choice in the changes, once it is known.
fn settle(
    shell: &mut Shell,
    code: &CodeBlock,
    old: &ReviewView,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Ready {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return Ready::No;
    };
    let is_shown = open.shown.as_ref() == Some(&code.reads);
    let changes = match &code.reads {
        Reads::Run => {
            show_run(shell, old);
            return Ready::Yes;
        }
        Reads::Nothing => Changes::default(),
        Reads::Files(paths) => view::code_of_files(old, paths),
        Reads::Requests(codes) => match read(open, codes) {
            Some(Some(Ok(_))) if is_shown => return Ready::Yes,
            Some(Some(Ok(diff))) => Changes::all(diff.clone()),
            Some(Some(Err(error))) => {
                let refusal = (open.review(shell, false))
                    .map(|review| view::refusal(&review, Answering::Diff, error));
                return refusal.map_or(Ready::No, Ready::Failed);
            }
            Some(None) => return Ready::No,
            None => {
                ask(shell, codes.clone(), window, cx);
                return Ready::No;
            }
        },
    };
    if is_shown {
        return Ready::Yes;
    }
    let by_hand: HashMap<_, _> = (code.repos.iter())
        .flat_map(|repo| repo.files.iter())
        .filter_map(|file| {
            let words = file.by_hand.clone()?;
            Some(((file.key.repo.clone(), file.path.clone()), words))
        })
        .collect();
    let pane = &mut shell.review.changes;
    (pane.one_column, pane.by_hand) = (true, by_hand);
    swap(shell, code.reads.clone(), |pane| pane.set_changes(changes));
    shell.review.keep_lost_comment(cx);
    shell.review.place_notes();
    neighbour(shell, window, cx);
    Ready::Yes
}

/// `None`: never asked for. `Some(None)`: on its way.
fn read<'a>(open: &'a Guided, codes: &[RequestCode]) -> Option<&'a Option<ClientResult<DiffData>>> {
    let read = open.diffs.iter().find(|(of, _)| of == codes);
    read.map(|(_, read)| read)
}

fn ask(shell: &mut Shell, codes: Vec<RequestCode>, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    open.diffs.push((codes.clone(), None));
    let (task, execution) = (open.task.clone(), open.execution.clone());
    let of = codes.clone();
    let job = move |client: &dyn ServiceClient| {
        let mut all = DiffData::default();
        for code in &of {
            let diff = client.request_diff(&execution, code)?;
            all.files.extend(diff.files.into_iter().map(|mut file| {
                if of.len() > 1 && file.repo.is_empty() {
                    file.repo.clone_from(&code.repo);
                }
                file
            }));
        }
        Ok(all)
    };
    reads::run(
        shell,
        &task.clone(),
        window,
        cx,
        job,
        move |shell, read, _, _| {
            let guided = shell.review.guided.of(&task);
            let waits = guided.and_then(|guided| {
                let mut diffs = guided.diffs.iter_mut();
                diffs.find(|(of, _)| *of == codes)
            });
            // Asked for again since: that answer is the good one.
            if let Some((_, waits @ None)) = waits {
                *waits = Some(read);
            }
        },
    );
}

/// The code of the next request is read before the human gets there.
fn neighbour(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return;
    };
    let next = open.review(shell, false).and_then(|review| {
        let after = beside(&review, true)?;
        let mut writing = open.writing.clone();
        writing.select(after);
        let review = Review {
            writing: &writing,
            ..review
        };
        view::code(&review).map(|code| code.reads)
    });
    if let Some(Reads::Requests(codes)) = next
        && read(open, &codes).is_none()
    {
        ask(shell, codes, window, cx);
    }
}

/// Once drawn: the files that were on screen count as seen.
fn seen_after(shell: &Shell, code: &CodeBlock, window: &mut Window, cx: &mut Context<Shell>) {
    let files = shell.review.changes.shown().diff().files.iter().enumerate();
    let left: Vec<_> = files
        .filter_map(|(n, file)| {
            let mut all = code.repos.iter().flat_map(|repo| repo.files.iter());
            let of = all.find(|of| view::is_of(file, &of.key.repo, &of.path))?;
            (!of.seen).then(|| (n, of.key.clone()))
        })
        .collect();
    if left.is_empty() {
        return;
    }
    let weak = cx.entity().downgrade();
    window.on_next_frame(move |_, cx| {
        let _ = weak.update(cx, |shell, cx| {
            let pane = &shell.review.changes;
            let seen: Vec<_> = (left.into_iter())
                .filter(|(n, _)| pane.is_in_view(*n))
                .map(|(_, key)| key)
                .collect();
            if !seen.is_empty() {
                change(shell, cx, |open| {
                    seen.into_iter().for_each(|key| open.writing.see(key));
                });
            }
        });
    });
}
