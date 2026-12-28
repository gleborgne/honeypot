//! One point on its line: its sign or its box, its number, what is said of it, where it was
//! written, and what can be done with it.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::projection::PointState as S;

use super::form;
use super::gestures::act;
use super::{menu_of, open, places};
use crate::app::Shell;
use crate::screens::close_task::project_of;
use crate::screens::{cut_notice, description, pickers};
use honeypot_client::description as links;

use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{
    self as model, Gesture, Picture, PlaceWords, PointGesture, PointKey, PointRow, Sight,
};

/// The sign, then the number: the text starts after them.
const SIGN: f32 = 18.;
const NUMBER: f32 = 28.;
/// In the narrow column of a task.
const NUMBER_NARROW: f32 = 18.;
const GAP: f32 = 10.;

/// How the rows stand.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// Not the room for the buttons at the right of the text.
    pub narrow: bool,
}

/// A name for what is drawn, one per point.
pub fn part(name: &str, key: &PointKey) -> SharedString {
    match key {
        PointKey::Shared(id) => format!("{name}-{id}"),
        PointKey::Private(id) => format!("{name}-mine-{id}"),
    }
    .into()
}

/// A line of the list. The caller draws what separates it from the one before.
pub fn render(
    shell: &Shell,
    sight: &Sight<'_>,
    row: &PointRow,
    shape: Shape,
    cx: &mut Context<Shell>,
) -> Div {
    let task = &sight.task.id;
    let unfolded = shell.points.is_open(task, &row.key);
    let edits = form::edits(shell, task, &row.key);
    let asked = (!edits)
        .then(|| form::title(shell, task, &row.key))
        .flatten();
    let number = div()
        .flex_none()
        .w(px(if shape.narrow { NUMBER_NARROW } else { NUMBER }))
        .text_color(c(theme::TEXT_SUBTLE))
        .children(row.number.map(|n| n.to_string()));
    let mut text = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(title(task, row, unfolded, cx));
    if !unfolded {
        text = text
            .children(row.line.clone().map(said))
            .children(signs(shell, sight, row, cx));
    }
    if !edits {
        text = text.children(form::render(shell, task, &row.key, cx));
    }
    let side = (row.side.iter())
        .chain(&row.leaves)
        .chain(&asked)
        .map(|words| meta(words.clone()));
    // Keep only icons beside the text in the narrow drawer. A labelled
    // action (share, take back, cancel a promise) can take its entire width.
    let mut icons = Vec::new();
    let mut actions = Vec::new();
    if asked.is_none() {
        let cut = shell.store.cut_for(task).is_some();
        for gesture in &row.gestures.main {
            let item = one(task, &row.key, gesture, unfolded, cut, cx);
            if shape.narrow && gesture.kind == PointGesture::Edit {
                icons.push(item);
            } else {
                actions.push(item);
            }
        }
        if !cut && !row.gestures.menu.is_empty() {
            let item = menu(shell, task, &row.key, &row.gestures.menu, cx).into_any_element();
            if shape.narrow && !icons.is_empty() {
                icons.push(item);
            } else {
                actions.push(item);
            }
        }
    }
    let judged = row.gestures.offers(PointGesture::Good);
    let folds = asked.is_none() && (judged || unfolded);
    let fold = folds.then(|| chevron(task, row, unfolded, cx));
    let has_side = row.side.is_some()
        || row.leaves.is_some()
        || asked.is_some()
        || !actions.is_empty()
        || fold.is_some();
    let side = div()
        .flex()
        .flex_wrap()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .children(side)
        .children(actions)
        .children(fold);
    let head = div()
        .flex()
        .items_start()
        .gap(px(GAP))
        .child(sign(shell, sight, row, cx))
        .children(row.tick.is_none().then_some(number));
    let head = if shape.narrow {
        let head = head.child(text.children(has_side.then(|| side.pt_1())));
        head.children(
            (!icons.is_empty())
                .then(|| div().flex().flex_col().flex_none().gap_1().children(icons)),
        )
    } else {
        head.child(text).child(side.min_h(px(28.)))
    };
    let line = div().flex().flex_col().py(px(10.)).child(head);
    if !unfolded {
        return line;
    }
    let told = open::told(sight, &row.key);
    line.children(told.map(|told| {
        let left = if shape.narrow {
            0.
        } else if row.tick.is_some() {
            26. + GAP
        } else {
            SIGN + NUMBER + 2. * GAP
        };
        div()
            .pl(px(left))
            .pt(px(10.))
            .child(open::rounds(shell, sight, &told, shape.narrow, cx))
    }))
}

pub fn meta(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

fn said(text: String) -> Div {
    div()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text)
}

/// The sign of a state, the same everywhere. `id`: of its movement, while an agent works on it.
pub fn state_sign(id: impl Into<ElementId>, state: S) -> AnyElement {
    let color = match state {
        S::Doing => {
            let sign = div().text_color(c(theme::RUNNING)).child(spinner(id));
            return sign.into_any_element();
        }
        S::ToCheck => theme::TEXT,
        S::Good => theme::SUCCESS,
        _ => theme::TEXT_SUBTLE,
    };
    icon_colored(model::state_icon(state), ICON, color).into_any_element()
}

/// The box of a point that can leave, else the sign of its state.
fn sign(shell: &Shell, sight: &Sight<'_>, row: &PointRow, cx: &mut Context<Shell>) -> Div {
    let place = div().flex().flex_none().w(px(SIGN)).pt(px(3.));
    let (PointKey::Shared(id), Some(label)) = (&row.key, &row.tick) else {
        let state = |id: u64| sight.task.points.iter().find(|p| p.id == id);
        let state = match &row.key {
            PointKey::Shared(id) => state(*id).map(|p| p.state),
            PointKey::Private(_) => None,
        };
        let sign = match state {
            Some(state) => state_sign(part("point-doing", &row.key), state),
            None => icon_colored(AppIcon::Private, ICON, theme::TEXT_SUBTLE).into_any_element(),
        };
        return place.child(sign);
    };
    let (task, id) = (sight.task.id.clone(), *id);
    let on = (shell.points.checked.get(&task)).is_some_and(|checked| checked.contains(&id));
    div().flex_none().child(
        badge(
            part("point-tick", &row.key),
            label.clone(),
            row.number.unwrap_or_default(),
            on,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            let checked = shell.points.checked.entry(task.clone()).or_default();
            if !checked.remove(&id) {
                checked.insert(id);
            }
            cx.notify();
        })),
    )
}

pub(super) fn badge(
    id: SharedString,
    label: impl Into<SharedString>,
    number: u32,
    on: bool,
) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .role(Role::CheckBox)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(26.))
            .h(px(26.))
            .px_1()
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .text_size(theme::text_secondary())
            .border_color(c(if on {
                theme::TEXT
            } else {
                theme::BORDER_STRONG
            }))
            .bg(c(if on { theme::TEXT } else { theme::SURFACE }))
            .text_color(c(if on { theme::SURFACE } else { theme::TEXT }))
            .hover(|style| style.border_color(c(theme::TEXT))),
    )
    .child(number.to_string())
}

/// Its words. A click unfolds the point, or folds it.
fn title(task: &TaskId, row: &PointRow, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (task, key) = (task.clone(), row.key.clone());
    let name = match row.number {
        Some(n) => format!("{n}. {}", row.title),
        None => row.title.clone(),
    };
    let title = focusable(
        div()
            .id(part("point-title", &row.key))
            .rounded(theme::radius_tiny())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(open),
    )
    .child(row.title.clone())
    .on_click(cx.listener(move |shell, _, _, cx| {
        flip(shell, &task, &key, cx);
    }));
    if open {
        title.font_weight(FontWeight::SEMIBOLD)
    } else {
        title
    }
}

fn flip(shell: &mut Shell, task: &TaskId, key: &PointKey, cx: &mut Context<Shell>) {
    if shell.points.is_open(task, key) {
        shell.points.open.remove(task);
    } else {
        shell.points.open.insert(task.clone(), key.clone());
    }
    cx.notify();
}

fn chevron(task: &TaskId, row: &PointRow, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (task, key) = (task.clone(), row.key.clone());
    let icon = if open {
        AppIcon::ChevronUp
    } else {
        AppIcon::ChevronDown
    };
    icon_button(
        part("point-open", &row.key),
        icon,
        model::unfold_words(open),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, _, cx| flip(shell, &task, &key, cx)))
}

/// Where it was written, then its pictures.
fn signs(shell: &Shell, sight: &Sight<'_>, row: &PointRow, cx: &mut Context<Shell>) -> Option<Div> {
    let task = &sight.task.id;
    let place = (row.place.as_ref()).map(|words| place(task, &row.key, words, cx));
    let pictures = pictures(shell, sight, "point", &row.key, &row.pictures, cx);
    if place.is_none() && pictures.is_empty() {
        return None;
    }
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .children(place)
            .children(pictures),
    )
}

fn small(icon: AppIcon, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .min_w_0()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon_colored(icon, ICON_SMALL, theme::TEXT_SUBTLE))
        .child(div().min_w_0().child(text.into()))
}

/// The place, which opens it when it still exists.
pub fn place(
    task: &TaskId,
    key: &PointKey,
    words: &PlaceWords,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let shown = small(words.icon, words.text.clone());
    let Some(target) = words.opens.clone() else {
        return shown.into_any_element();
    };
    let label = words.hint.clone().unwrap_or_else(|| words.text.clone());
    let task = task.clone();
    let excerpt = words.excerpt.clone();
    let shown = focusable(
        shown
            .id(part("point-place", key))
            .cursor_pointer()
            .rounded(theme::radius_tiny())
            .role(Role::Link)
            .aria_label(label.clone())
            .hover(|s| s.text_color(c(theme::TEXT))),
    );
    with_tooltip(shown, label.into())
        .on_click(cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            places::open(shell, &task, &target, excerpt.as_deref(), window, cx);
        }))
        .into_any_element()
}

/// The pictures by their name: a click shows one large.
pub fn pictures(
    shell: &Shell,
    sight: &Sight<'_>,
    of: &str,
    key: &PointKey,
    pictures: &[Picture],
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let links: Vec<String> = pictures
        .iter()
        .map(|picture| links::image_link(&picture.file))
        .collect();
    let task = sight.task;
    let ready = description::pictures(shell, &project_of(task), &task.id, &links.join("\n"));
    let one = |(n, picture): (usize, &Picture)| {
        let shown = small(AppIcon::Pictures, picture.label.clone());
        let Some(image) = ready.get(&picture.file).map(Arc::clone) else {
            return shown.into_any_element();
        };
        focusable(
            shown
                .id(part(&format!("{of}-picture-{n}"), key))
                .cursor_pointer()
                .rounded(theme::radius_tiny())
                .role(Role::Button)
                .aria_label(picture.label.clone())
                .hover(|s| s.text_color(c(theme::TEXT))),
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            cx.stop_propagation();
            shell.lightbox = Some(Arc::clone(&image));
            cx.notify();
        }))
        .into_any_element()
    };
    pictures.iter().enumerate().map(one).collect()
}

fn one(
    task: &TaskId,
    key: &PointKey,
    gesture: &Gesture,
    main: bool,
    cut: bool,
    cx: &mut Context<Shell>,
) -> AnyElement {
    use PointGesture as G;
    let kind = gesture.kind;
    let id = part(&format!("point-{kind:?}").to_lowercase(), key);
    let (of, at) = (task.clone(), key.clone());
    let go = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        act(shell, &of, &at, kind, window, cx);
    };
    if kind == G::Edit {
        let label = gesture.label.clone().into();
        let lines = cut_notice::named(label, cut);
        let button = icon_button_lines(id, gesture.icon, lines, IconBtnKind::Ghost);
        return cut_notice::writing_icon(button, cut, cx, go).into_any_element();
    }
    let look = match kind {
        G::Good if main => BtnKind::Primary,
        G::Good | G::Redo => BtnKind::Secondary,
        _ => BtnKind::Ghost,
    };
    let button = low(button(id, gesture.label.clone(), look));
    let button = match (&gesture.hint, cut) {
        (Some(hint), false) => with_tooltip(button, hint.clone().into()),
        _ => button,
    };
    if look == BtnKind::Primary {
        cut_notice::writing_main(button, cut, cx, go).into_any_element()
    } else {
        cut_notice::writing(button, cut, cx, go).into_any_element()
    }
}

/// "…": move, drop, delete.
fn menu(
    shell: &Shell,
    task: &TaskId,
    key: &PointKey,
    menu: &[Gesture],
    cx: &mut Context<Shell>,
) -> Div {
    let which = menu_of(task, key);
    let open = shell.open_menu == Some(which);
    let button = icon_button(
        part("point-more", key),
        AppIcon::More,
        model::menu_words(menu, false),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |shell, _, _, cx| pickers::toggle(shell, which, cx)));
    let list = open.then(|| {
        let rows: Vec<_> = (menu.iter())
            .map(|gesture| {
                let (of, at, kind) = (task.clone(), key.clone(), gesture.kind);
                pickers::choice_row(
                    part(&format!("point-menu-{kind:?}").to_lowercase(), key),
                    gesture.icon,
                    gesture.label.clone(),
                    gesture.hint.clone(),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    act(shell, &of, &at, kind, window, cx);
                }))
            })
            .collect();
        let list = pickers::menu_box("point-menu").role(Role::Menu);
        pickers::below(list.children(rows), true).top(px(ICON_BUTTON + 4.))
    });
    div().relative().child(button).children(list)
}
