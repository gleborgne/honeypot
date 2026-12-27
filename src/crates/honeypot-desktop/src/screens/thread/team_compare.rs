//! Two versions of a file side by side, in the place of the cards of the team: what each author
//! added on green, and what the human can do of them.

use std::sync::Arc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::RequestId;
use honeypot_core::team_view::{MarkedFile, VersionAction};

use super::home_state::busy_line;
use super::page_parts::PAGE_SIDE;
use super::reload;
use super::team_page::{buttons, frame, small};
use super::team_state::{self, Key, close_compare, red_line};
use crate::app::Shell;
use crate::dictation;
use crate::screens::lifecycle;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layout::{hold_page_scroll, viewport_height};
use honeypot_ui::theme::{self, c};
use honeypot_view::team::{CodeLine, Comparison, Settle, Side};

/// The narrowest version: with less, one goes under the other.
const VERSION: f32 = 360.;
const LINE: f32 = 22.;
/// What the rest of the window takes, around the lines.
const AROUND: f32 = 460.;
/// However low the window, this many lines show.
const FEWEST: f32 = 8.;

/// `None`: nothing is compared. `width`: the room of the page.
pub(super) fn view(
    shell: &mut Shell,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let compare = shell.thread.team().compare.as_ref()?;
    if compare.stale && !compare.reading {
        team_state::read_versions(shell, window, cx);
    }
    let team = shell.thread.team();
    let compare = team.compare.as_ref()?;
    let told = compare.read.as_ref();
    let told = told.map(|read| read.comparison(team.view.as_ref(), compare.opened));
    let failed = compare.failed.clone();
    let page = div().flex().flex_col().flex_none().gap(px(18.));
    let Some(told) = told else {
        let state = match failed {
            Some(why) => red_line(why),
            None => busy_line("team-compare-reading", tr("ui.team.compare.reading")),
        };
        let page = page.child(top(None, cx)).child(state);
        return Some(page.children(retry(shell, cx)).into_any_element());
    };
    let foot = foot(shell, &told, window, cx);
    let page = page
        .child(top(Some(&told), cx))
        .children(failed.map(red_line))
        .children(retry(shell, cx))
        .child(versions(shell, &told, width - 2. * PAGE_SIDE, window, cx))
        .child(foot);
    Some(page.into_any_element())
}

/// The way back, then which file it is.
fn top(told: Option<&Comparison>, cx: &mut Context<Shell>) -> Div {
    let back = lifecycle::square(
        "team-compare-back",
        AppIcon::Back,
        tr("ui.team.compare.back"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, window, cx| close_compare(this, window, cx)));
    let words = told.map(|told| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(theme::text_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(told.title.clone()),
            )
            .child(small(told.detail.clone()))
    });
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(back)
        .children(words)
}

/// "Try again", when the versions could not be read.
fn retry(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let compare = shell.thread.team().compare.as_ref()?;
    compare.failed.as_ref()?;
    let again = card_button(button(
        "team-compare-retry",
        tr("ui.team.retry"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|this, _, window, cx| team_state::read_versions(this, window, cx)));
    Some(buttons().child(again))
}

fn versions(
    shell: &Shell,
    told: &Comparison,
    width: f32,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let Some(compare) = &shell.thread.team().compare else {
        return div();
    };
    let beside = width >= 2. * VERSION + 16.;
    let room = (viewport_height(window) - AROUND).max(FEWEST * LINE);
    let room = if beside { room } else { room / 2. };
    let sides = [&told.left, &told.right].into_iter().zip(&compare.scrolls);
    let sides = sides.enumerate().map(|(ix, (side, scroll))| {
        let view = version(ix, side, scroll, room.max(FEWEST * LINE), cx);
        if beside {
            view.flex_1().flex_basis(relative(0.))
        } else {
            view
        }
    });
    let row = div().flex().min_w_0().gap_4();
    let row = if beside {
        row.items_start()
    } else {
        row.flex_col()
    };
    row.children(sides)
}

/// One version: whose it is, then the file.
fn version(
    ix: usize,
    side: &Side,
    scroll: &UniformListScrollHandle,
    room: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let head = div()
        .px_4()
        .py_3()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(side.title.clone()),
        )
        .children(side.said.clone().map(small))
        .children(instead(ix, side, cx));
    let note = side.note.clone().map(|note| {
        small(note)
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
    });
    let code = (!side.lines.is_empty()).then(|| {
        div()
            .py_2()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(lines(ix, side, scroll, room))
    });
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_section())
        .child(head)
        .children(code)
        .children(note)
}

/// "Show instead: Version of Textes", when more than two agents change the file.
fn instead(side_ix: usize, side: &Side, cx: &mut Context<Shell>) -> Option<Div> {
    if side.instead.is_empty() {
        return None;
    }
    let others = side.instead.iter().enumerate().map(|(ix, other)| {
        let which = other.which.clone();
        let id = SharedString::from(format!("team-instead-{side_ix}-{ix}"));
        button(id, other.label.clone(), BtnKind::Ghost).on_click(cx.listener(
            move |this, _, window, cx| {
                team_state::compare_instead(this, which.clone(), window, cx);
            },
        ))
    });
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .pt_1()
            .child(small(tr("ui.team.compare.instead")))
            .children(others.collect::<Vec<_>>()),
    )
}

/// Only the lines on screen are drawn: a file may be long.
fn lines(ix: usize, side: &Side, scroll: &UniformListScrollHandle, room: f32) -> impl IntoElement {
    let (count, rows, held) = (side.lines.len(), Arc::clone(&side.lines), scroll.clone());
    let height = (count as f32 * LINE).min(room);
    uniform_list(("team-version", ix), count, move |range, _, _| {
        range
            .filter_map(|ix| Some(code_line(rows.get(ix)?)))
            .collect::<Vec<_>>()
    })
    .with_width_from_item(side.widest)
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(scroll)
    .on_scroll(move |_, _, cx| hold_page_scroll(&held, cx))
    .w_full()
    .h(px(height))
    .font_family(theme::mono())
    .text_size(theme::text_log())
}

fn code_line(line: &CodeLine) -> Div {
    let row = div()
        .flex()
        .items_center()
        .w_full()
        .h(px(LINE))
        .px(px(14.))
        .whitespace_nowrap()
        .child(
            div()
                .flex_none()
                .w(px(15.))
                .children(line.added.then_some("+")),
        )
        // Spaces at the start of a line hold.
        .child(div().flex_none().child(line.text.replace('\t', "    ")));
    if line.added {
        row.bg(c(theme::SUCCESS).opacity(0.11))
    } else {
        row
    }
}

/// What the human can do of the two versions, or why there is nothing to do.
fn foot(shell: &mut Shell, told: &Comparison, window: &mut Window, cx: &mut Context<Shell>) -> Div {
    let card = frame(false).gap_3();
    let Some(settle) = &told.settle else {
        return card.children(told.read_only.clone().map(|why| div().child(why)));
    };
    let key = Key::Settle(settle.request.clone());
    let mut keep = buttons();
    for (ix, choice) in settle.keep.iter().enumerate() {
        let id = SharedString::from(format!("team-keep-{ix}"));
        let (request, action) = (settle.request.clone(), choice.action.clone());
        let pressed = id.clone();
        keep = keep.child(team_state::gesture(
            shell,
            &key,
            (id, choice.label.clone(), BtnKind::Secondary),
            cx,
            move |this, window, cx| send(this, &request, &action, pressed.clone(), window, cx),
        ));
    }
    card.child(keep)
        .children(say(shell, settle, window, cx))
        .children(unite(shell, settle, cx))
        .children(team_state::failed_line(shell, &key))
        .child(small(settle.kept.clone()))
}

/// "Say what to keep": the words go to the supervisor.
fn say(
    shell: &mut Shell,
    settle: &Settle,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let say = settle.say.as_ref()?;
    let words = shell.thread.team().compare.as_ref()?.words.clone();
    let words = words.unwrap_or_else(|| {
        let example = say.example.clone();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(example));
        let request = settle.request.clone();
        cx.subscribe_in(
            &input,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    send_words(shell, &request, window, cx);
                }
            },
        )
        .detach();
        if let Some(compare) = &mut shell.thread.team_mut().compare {
            compare.words = Some(input.clone());
        }
        input
    });
    let request = settle.request.clone();
    let key = Key::Settle(request.clone());
    let send = team_state::gesture(
        shell,
        &key,
        ("team-say".into(), say.label.clone(), BtnKind::Secondary),
        cx,
        move |this, window, cx| send_words(this, &request, window, cx),
    );
    let quiet = shell.thread.team().is_busy(&key);
    let field = Input::new(&words)
        .disabled(quiet)
        .aria_label(say.label.clone());
    let field = dictation::beside(&words, field, cx);
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w(px(260.)).child(field))
            .child(send),
    )
}

fn send_words(
    shell: &mut Shell,
    request: &RequestId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let compare = shell.thread.team().compare.as_ref();
    let Some(words) = compare.and_then(|compare| compare.words.clone()) else {
        return;
    };
    let text = words.read(cx).value().trim().to_owned();
    if text.is_empty() {
        words.focus_handle(cx).focus(window, cx);
        return;
    }
    let action = VersionAction::Say { text };
    send(shell, request, &action, "team-say".into(), window, cx);
}

/// Nobody leads the team any more: the human unites the file in their editor, on the computer
/// that has it.
fn unite(shell: &Shell, settle: &Settle, cx: &mut Context<Shell>) -> Option<Div> {
    let unite = settle.unite.as_ref()?;
    let here = shell.thread.task.as_ref();
    if !here.is_some_and(|task| shell.store.is_here(task)) {
        return Some(small(unite.on_phone.clone()));
    }
    let request = settle.request.clone();
    let key = Key::Settle(request.clone());
    let mark = move |action: VersionAction, id: &'static str| {
        let request = request.clone();
        move |this: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
            send(this, &request, &action, id.into(), window, cx);
        }
    };
    let open = team_state::gesture(
        shell,
        &key,
        ("team-unite".into(), unite.open.clone(), BtnKind::Secondary),
        cx,
        mark(VersionAction::Unite, "team-unite"),
    );
    let part = div().flex().flex_col().gap_3();
    let Some((hint, label)) = &unite.opened else {
        return Some(part.child(buttons().child(open)));
    };
    let done = team_state::gesture(
        shell,
        &key,
        ("team-united".into(), label.clone(), BtnKind::Primary),
        cx,
        mark(VersionAction::United, "team-united"),
    );
    Some(
        part.child(div().child(hint.clone()))
            .child(buttons().child(done).child(open)),
    )
}

fn send(
    shell: &mut Shell,
    request: &RequestId,
    action: &VersionAction,
    pressed: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (request, asked, settled) = (request.clone(), action.clone(), request.clone());
    let opens = *action == VersionAction::Unite;
    team_state::ask(
        shell,
        (Key::Settle(request.clone()), pressed),
        window,
        cx,
        move |client, task| client.settle_versions(task, &request, &asked),
        move |shell, task, file: Option<MarkedFile>, window, cx| {
            // The human may be on another task by now: nothing opens over it.
            let here = shell.thread.task.as_ref() == Some(task);
            // Nor does an answer close other versions, opened meanwhile.
            let compare = shell.thread.team_of(task);
            let compare = compare.and_then(|team| team.compare.as_mut());
            let compare = compare.filter(|compare| compare.is_about(&settled));
            let shown = compare.is_some();
            if opens {
                if let Some(compare) = compare {
                    compare.opened = true;
                }
                if let Some(file) = file.filter(|_| here)
                    && let Err(why) = crate::editor::open(&file.file.to_string_lossy())
                {
                    shell.cockpit.life.error = Some(why);
                }
            } else if here {
                if shown {
                    close_compare(shell, window, cx);
                }
                reload(shell);
            } else if let Some(team) = shell.thread.team_of(task).filter(|_| shown) {
                team.compare = None;
            }
        },
    );
}
