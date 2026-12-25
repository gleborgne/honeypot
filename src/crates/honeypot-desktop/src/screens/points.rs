//! Quick capture is independent of the current route, project filter and selected task.
use std::sync::Arc;

use super::{
    close_task::project_of,
    description::{self, Incoming},
    launch::LaunchDialog,
};
use crate::app::{Route, Shell};
use crate::prefs;
use crate::screens::code_changed::{self, Resend};
use crate::screens::decision_queue;
use crate::screens::decisions::sending;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_client::board::BoardTask;
use honeypot_core::{PointPromise, TaskId};
use honeypot_ui::checkbox::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::markdown_box::{BoxView, MarkdownBox};
use honeypot_ui::theme::{self, c};
use honeypot_view::{points as model, viewmodel::status_label_key};
use std::collections::{HashMap, HashSet};
mod included;
mod writing;
pub use included::{edit, included, list};
use writing::receive;
pub(super) use writing::store;

#[derive(Default)]
struct Draft {
    text: String,
    files: Vec<(String, Incoming)>,
    review: bool,
    replaces: Option<u64>,
}

pub struct Points {
    pub open: bool,
    back: Option<WeakFocusHandle>,
    restore: bool,
    search: Entity<InputState>,
    cursor: usize,
    scroll: ScrollHandle,
    target: Option<TaskId>,
    last: Option<TaskId>,
    text: MarkdownBox,
    drafts: HashMap<TaskId, Draft>,
    excluded: HashMap<TaskId, HashSet<u64>>,
    batch: Option<Batch>,
    busy: bool,
    error: Option<SharedString>,
    collect: bool,
}
struct Batch {
    request: Option<honeypot_core::RequestId>,
    comment: String,
    ids: Vec<u64>,
    /// The code the human saw after the review: it takes the place of the one of the review.
    seen: Option<String>,
}
impl Points {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.points.search")));
        cx.subscribe_in(
            &search,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    shell.points.cursor = 0;
                    shell.points.scroll.scroll_to_item(0);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(t) = matches(shell, cx).get(shell.points.cursor) {
                        open(shell, Some(t.id.clone()), window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();
        let text = MarkdownBox::new(tr("ui.points.placeholder"), window, cx);
        cx.subscribe_in(
            text.editor(),
            window,
            |shell: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    shell.points.error = None;
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            open: false,
            back: None,
            restore: false,
            search,
            cursor: 0,
            scroll: ScrollHandle::new(),
            target: None,
            last: None,
            text,
            drafts: HashMap::new(),
            excluded: HashMap::new(),
            busy: false,
            error: None,
            batch: None,
            collect: false,
        }
    }
    pub fn close(&mut self) -> bool {
        if !self.open {
            return false;
        }
        if !self.busy && self.batch.take().is_none() {
            self.open = false;
            self.restore = true;
        }
        true
    }
    pub fn docked(&self) -> bool {
        self.open && self.target.is_some() && self.collect && self.batch.is_none() && !self.busy
    }
    pub fn editor_focused(&self, window: &Window, cx: &App) -> bool {
        self.text
            .editor()
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
    }
    pub fn writing(&self) -> bool {
        self.open && self.target.is_some() && self.batch.is_none() && !self.busy
    }
}

pub fn restore_focus(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if std::mem::take(&mut shell.points.restore) {
        let back = shell.points.back.take().and_then(|h| h.upgrade());
        shell.take_focus(back, window, cx);
    }
}
fn matches<'a>(shell: &'a Shell, cx: &App) -> Vec<&'a BoardTask> {
    model::destinations(
        &shell.store.board,
        &shell.points.search.read(cx).value(),
        shell.points.last.as_ref(),
        prefs::point_pin().as_deref(),
        |task, p| shell.store.at(task).project_name(p),
    )
}
pub fn open(shell: &mut Shell, task: Option<TaskId>, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.points.busy || shell.startup.ready || shell.new_task.is_open() {
        return;
    }
    shell.shortcuts.cancel();
    let st = &mut shell.points;
    if !st.open {
        st.back = window.focused(cx).map(|h| h.downgrade());
    }
    st.restore = false;
    st.open = true;
    st.error = None;
    st.batch = None;
    if let Some(old) = st.target.take() {
        st.drafts.entry(old).or_default().text = st.text.value(cx);
    }
    if let Some(t) = task
        .as_ref()
        .and_then(|id| shell.store.board_task(id))
        .filter(|t| t.closed_at.is_none())
    {
        let draft = st.drafts.entry(t.id.clone()).or_insert_with(|| Draft {
            review: model::review(t),
            ..Default::default()
        });
        if draft.text.is_empty() && draft.replaces.is_none() {
            draft.review = model::review(t);
        }
        st.target = Some(t.id.clone());
        st.text.set_value(draft.text.clone(), window, cx);
        st.text.focus(window, cx);
    } else {
        st.cursor = 0;
        st.search.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.focus(window, cx)
        });
    }
    cx.notify()
}
pub fn label(n: usize) -> SharedString {
    if n == 0 {
        tr("ui.points.add")
    } else {
        trn("ui.points.count", n)
    }
}
pub fn entry(t: &BoardTask, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let id = t.id.clone();
    t.closed_at.is_none().then(|| {
        button("task-points", label(model::pending(t)), BtnKind::Secondary).on_click(cx.listener(
            move |this, _, w, cx| {
                cx.stop_propagation();
                open(this, Some(id.clone()), w, cx)
            },
        ))
    })
}
fn close_button(st: &Points, cx: &mut Context<Shell>) -> Stateful<Div> {
    dialog_close("points-x", !st.busy).on_click(cx.listener(|this, _, _, cx| {
        this.points.close();
        cx.notify()
    }))
}
fn picker(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.points;
    let tasks = matches(shell, cx);
    let mut list = div()
        .id("point-results")
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&st.scroll);
    if tasks.is_empty() {
        list = list.child(muted(tr("ui.points.none")));
    }
    let pin = prefs::point_pin();
    for (i, t) in tasks.into_iter().enumerate() {
        let id = t.id.clone();
        let status = tr(t
            .status
            .map(status_label_key)
            .unwrap_or("ui.board.group.later"));
        let mut labels: Vec<_> = t
            .projects
            .iter()
            .map(|p| shell.store.at(&id).project_name(p))
            .collect();
        labels.extend(t.group_names.clone());
        labels.push(status.to_string());
        if pin.as_deref() == Some(id.as_str()) {
            labels.push(tr("ui.points.pinned").to_string());
        }
        if st.last.as_ref() == Some(&id) {
            labels.push(tr("ui.points.last").to_string());
        }
        let n = model::pending(t);
        let mut line = focusable(
            div()
                .id(format!("point-to-{id}"))
                .flex()
                .items_center()
                .gap_3()
                .flex_none()
                .cursor_pointer()
                .rounded(theme::radius())
                .p_2()
                .role(Role::Button)
                .aria_label(t.title.clone())
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(cx.listener(move |this, _, w, cx| open(this, Some(id.clone()), w, cx))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(t.title.clone())
                .child(muted(labels.join(" · "))),
        )
        .children((n != 0).then(|| muted(label(n))))
        .child(icon(AppIcon::ChevronRight, ICON_SMALL));
        if i == st.cursor {
            line = line.bg(c(theme::SURFACE_MUTED));
        }
        list = list.child(line);
    }
    let panel = modal_panel(555.)
        .max_h(relative(0.78))
        .child(dialog_title(tr("ui.points.choose"), close_button(st, cx)))
        .child(Input::new(&st.search).prefix(icon(AppIcon::Search, ICON)))
        .child(list);
    modal("point-search", panel)
}
pub(super) fn step(shell: &mut Shell, up: bool, cx: &mut Context<Shell>) {
    let n = matches(shell, cx).len();
    let st = &mut shell.points;
    if n != 0 {
        st.cursor = (st.cursor + if up { n - 1 } else { 1 }) % n;
        st.scroll.scroll_to_item(st.cursor);
        cx.notify();
    }
}
pub(super) fn picking(shell: &Shell) -> bool {
    shell.points.open && shell.points.target.is_none()
}

/// A rejection from Review also offers the pending points before it sends anything.
pub(super) fn preview_review(
    shell: &mut Shell,
    task: &TaskId,
    request: &honeypot_core::RequestId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Some(t) = shell.store.board_task(task) else {
        return false;
    };
    if model::selected(
        t,
        shell.points.excluded.entry(task.clone()).or_default(),
        PointPromise::Review,
    )
    .is_empty()
    {
        return false;
    }
    open(shell, Some(task.clone()), window, cx);
    prepare(shell, cx);
    if shell.points.batch.as_ref().and_then(|b| b.request.as_ref()) != Some(request) {
        shell.points.batch = None;
        shell.points.error = Some(tr("ui.points.stale"));
    }
    true
}

/// When the batch of this panel leaves: with the answer to a review, or with a launch.
fn moment(task: &BoardTask) -> PointPromise {
    match model::review(task) {
        true => PointPromise::Review,
        false => PointPromise::NextBatch,
    }
}

fn prepare(shell: &mut Shell, cx: &mut Context<Shell>) {
    let Some(t) = shell
        .points
        .target
        .as_ref()
        .and_then(|id| shell.store.board_task(id))
    else {
        return;
    };
    let when = moment(t);
    let ids = model::selected(
        t,
        shell.points.excluded.entry(t.id.clone()).or_default(),
        when,
    );
    if ids.is_empty() {
        return;
    }
    let request = shell
        .store
        .inbox
        .iter()
        .find(|d| {
            d.task == t.id
                && !d.agent_at_work
                && t.latest_execution.as_ref() == Some(&d.execution)
                && matches!(
                    d.body,
                    honeypot_client::DecisionBody::DiffReview { .. }
                        | honeypot_client::DecisionBody::PlanReview { .. }
                )
        })
        .map(|d| d.id.clone());
    if model::review(t) && request.is_none() {
        shell.points.error = Some(tr("ui.points.stale"));
        cx.notify();
        return;
    }
    let comment = if request.is_some() {
        shell.review.feedback(&t.id, cx)
    } else {
        String::new()
    };
    shell.points.batch = Some(Batch {
        request,
        comment,
        ids,
        seen: None,
    });
    cx.notify()
}
/// Sends the corrections, now that the human saw the code.
pub(super) fn submit_seen(
    shell: &mut Shell,
    seen: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(batch) = shell.points.batch.as_mut() {
        batch.seen = seen;
        submit(shell, window, cx);
    }
}
fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.points;
    if st.busy {
        return;
    }
    let (Some(task), Some(batch)) = (st.target.clone(), st.batch.as_ref()) else {
        return;
    };
    let ids = batch.ids.clone();
    if let Some(request) = batch.request.clone() {
        let comment = batch.comment.clone();
        let mut with = shell.review.words(&task, cx);
        if batch.seen.is_some() {
            with.seen.clone_from(&batch.seen);
        }
        let id = task.clone();
        let sent = request.to_string();
        let words = tr("ui.review.send_changes");
        if !sending::start(shell, &sent, words.clone()) {
            return;
        }
        shell.points.busy = true;
        description::spawn_on(
            Arc::clone(&shell.store.at(&task).client),
            window,
            cx,
            move |client| client.review_points(&id, &request, &ids, &comment, with),
            move |shell, result, w, cx| {
                let ours = decision_queue::holds(shell, &sent);
                let st = &mut shell.points;
                st.busy = false;
                if result.is_ok() {
                    st.batch = None;
                    // Before the queue moves on: it leaves the keyboard to an open dialog.
                    st.close();
                }
                sending::finish(shell, &sent, result.as_ref().err(), w, cx);
                // The points stay ready under the question about the code.
                if let Err(error) = &result
                    && code_changed::ask(shell, &sent, error, Resend::Points, words, w, cx)
                {
                    return;
                }
                shell.points.batch = None;
                let st = &mut shell.points;
                if result.is_ok() {
                    shell.review.forget(&task, w, cx);
                    st.excluded.remove(&task);
                    if ours && matches!(shell.route, Route::Review(_)) {
                        shell.review.from = None;
                        shell.go(Route::Decisions, w, cx);
                    }
                } else {
                    st.error = Some(tr(
                        if matches!(result,Err(honeypot_client::ClientError::Api{code,..}) if code=="review_stops")
                        {
                            "ui.points.stops"
                        } else {
                            "ui.points.stale"
                        },
                    ));
                }
                cx.notify()
            },
        );
    } else {
        // The dialog takes the ticked points: those of this batch.
        let launch = LaunchDialog::for_task(&task, &shell.store);
        st.batch = None;
        st.close();
        shell.launch = Some(launch);
    }
    cx.notify()
}

pub fn render(shell: &Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.points;
    let Some(t) = st.target.as_ref().and_then(|id| shell.store.board_task(id)) else {
        return picker(shell, cx);
    };
    let id = t.id.clone();
    let pin = prefs::point_pin().as_deref() == Some(id.as_str());
    let head = div().flex().items_center().gap_2().child(
        div()
            .flex_1()
            .min_w_0()
            .child(dialog_title(t.title.clone(), close_button(st, cx))),
    );
    let mut panel = modal_panel(630.).max_h(relative(0.89)).child(head);
    if st.busy {
        return modal("point-saving", panel.child(muted(tr("ui.points.saving"))));
    }
    let mut body = div()
        .id(if st.batch.is_some() {
            "point-preview"
        } else {
            "points-content"
        })
        .min_h_0()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3();
    let mut foot = div().flex().items_center().flex_wrap().gap_2().flex_none();
    if let Some(batch) = &st.batch {
        if !batch.comment.is_empty() {
            body = body
                .child(section_label(tr("ui.points.comments")))
                .child(batch.comment.clone());
        }
        if batch.request.is_none() && t.status.is_some_and(|s| !honeypot_client::api::is_final(s)) {
            body = body.child(muted(tr("ui.points.parallel")));
        }
        let action = if batch.request.is_some() {
            "ui.review.request_changes"
        } else {
            "ui.points.launch"
        };
        foot = foot
            .child(
                button("point-back", tr("ui.common.cancel"), BtnKind::Secondary).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.points.close();
                        cx.notify()
                    }),
                ),
            )
            .child(div().flex_1())
            .child(
                button("point-send", tr(action), BtnKind::Primary)
                    .on_click(cx.listener(|this, _, w, cx| submit(this, w, cx))),
            );
    } else {
        let draft = &st.drafts[&id];
        let mut pictures = description::pictures(shell, &project_of(t), &id, &st.text.value(cx));
        pictures.extend(
            draft
                .files
                .iter()
                .filter_map(|(name, file)| Some((name.clone(), file.preview_image()?))),
        );
        let editor = st.text.view(
            BoxView {
                id: "point-editor",
                label: tr("ui.points.add"),
                pictures,
                on_paste: description::on_paste(receive, cx),
                tools: description::tools("point-attach", &st.text, receive, cx),
                toggle: true,
                framed: true,
                rows: 5,
            },
            window,
            cx,
        );
        let kind = |review: bool, key: &'static str, cx: &mut Context<Shell>| {
            let task = id.clone();
            choice(key, tr(key), draft.review == review).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.points.drafts.entry(task.clone()).or_default().review = review;
                    cx.notify()
                },
            ))
        };
        let task = id.clone();
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    button("point-change", tr("ui.points.change"), BtnKind::Ghost)
                        .on_click(cx.listener(|this, _, w, cx| open(this, None, w, cx))),
                )
                .child(div().flex_1())
                .child(
                    choice(
                        "point-pin",
                        tr(if pin {
                            "ui.points.unpin"
                        } else {
                            "ui.points.pin"
                        }),
                        pin,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        prefs::pin_point((!pin).then(|| task.to_string()));
                        cx.notify()
                    })),
                ),
        );
        body = body
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(kind(false, "ui.points.extra", cx))
                    .child(kind(true, "ui.points.review", cx)),
            )
            .child(editor);
        if draft.replaces.is_some() {
            foot = foot.child(
                button("point-cancel", tr("ui.common.cancel"), BtnKind::Ghost).on_click(
                    cx.listener(|this, _, w, cx| {
                        let st = &mut this.points;
                        if let Some(task) = st.target.as_ref() {
                            st.drafts.insert(task.clone(), Draft::default());
                            st.text.set_value("", w, cx);
                        }
                        cx.notify()
                    }),
                ),
            );
        }
        let save = button(
            "point-save",
            tr(if draft.replaces.is_some() {
                "ui.points.update"
            } else {
                "ui.points.save"
            }),
            BtnKind::Primary,
        );
        let save = if st.text.value(cx).trim().is_empty() {
            disabled(save)
        } else {
            save.on_click(cx.listener(|this, _, w, cx| store(this, w, cx)))
        };
        foot = foot
            .child(
                choice("point-collect", tr("ui.points.collect"), st.collect).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.points.collect = !this.points.collect;
                        cx.notify()
                    },
                )),
            )
            .child(div().flex_1())
            .children(shell.shortcuts.label("save_point").map(muted))
            .child(save);
        panel = panel
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(c(theme::SURFACE_SOFT)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                description::take_drop(this, paths, receive, w, cx)
            }));
    }
    let none = Default::default();
    let leaving = model::selected(t, st.excluded.get(&id).unwrap_or(&none), moment(t));
    let n = leaving.len();
    for p in t.points.iter().rev() {
        let key = p.id;
        if st.batch.as_ref().is_some_and(|b| !b.ids.contains(&key)) {
            continue;
        }
        // A promised point leaves, or stays, whatever is ticked: it has no box.
        let taken = !p.state.can_leave() || p.promised.is_some();
        let checked = leaving.contains(&key);
        let edits = model::gestures(t, p).offers(model::PointGesture::Edit);
        let mut line = div().flex().items_center().gap_2();
        let kind = tr(if p.review {
            "ui.points.review"
        } else {
            "ui.points.extra"
        });
        if !taken && st.batch.is_none() {
            let task = id.clone();
            line = line
                .child(
                    checkbox(
                        SharedString::from(format!("point-tick-{key}")),
                        kind,
                        checked,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        included::toggle(this, &task, key);
                        cx.notify()
                    })),
                )
                .child(div().flex_1());
            if edits && st.text.value(cx).trim().is_empty() && st.drafts[&id].replaces.is_none() {
                let task = id.clone();
                let text = p.text.clone();
                let review = p.review;
                line = line.child(
                    icon_button(
                        format!("point-edit-{key}"),
                        AppIcon::Edit,
                        tr("ui.points.edit"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let draft = this.points.drafts.entry(task.clone()).or_default();
                        draft.replaces = Some(key);
                        draft.review = review;
                        this.points.text.set_value(text.clone(), w, cx);
                        this.points.text.focus(w, cx);
                        cx.notify()
                    })),
                );
            }
        } else {
            line = line
                .child(muted(kind))
                .children(taken.then(|| muted(model::state_word(p.state))));
        }
        let name = format!("point-text-{key}");
        let text = description::reading(shell, &name, &project_of(t), &id, &p.text, cx);
        body = body.child(
            div()
                .id(format!("point-{key}"))
                .flex()
                .flex_none()
                .flex_col()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .pt_2()
                .gap_2()
                .child(line)
                .child(text),
        );
    }
    if st.batch.is_none()
        && n > 0
        && st.text.value(cx).trim().is_empty()
        && st.drafts[&id].replaces.is_none()
    {
        foot = foot.child(
            button(
                "point-prepare",
                trn("ui.points.prepare", n),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|this, _, _, cx| prepare(this, cx))),
        );
    }
    panel = panel
        .child(body)
        .children(st.error.clone().map(muted))
        .child(foot);
    if st.docked() {
        return div()
            .absolute()
            .right_0()
            .top(px(64.))
            .bottom_0()
            .w(px(480.))
            .max_w(relative(0.94))
            .occlude()
            .child(
                panel
                    .w_full()
                    .max_w_full()
                    .h_full()
                    .max_h_full()
                    .rounded_none(),
            )
            .into_any_element();
    }
    modal("point-panel", panel)
}
