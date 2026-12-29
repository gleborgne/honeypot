//! What is planned in the project: the tasks that come back, those launched once at a date, and
//! what happens when the quota is empty.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_client::board::BoardTask;
use honeypot_core::repeat::{ProjectRepeats, RepeatView};

use super::overview::show_task;
use super::{Ask, Open, change, loading, parts, repeat_form, simply};
use crate::app::Shell;
use honeypot_client::project_sheet::SheetChange;
use honeypot_ui::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::rhythm::{last_words, trouble_words, when_words};
use honeypot_view::viewmodel::scheduled_when;

pub(super) fn render(shell: &Shell, open: &Open, cx: &mut Context<Shell>) -> Div {
    let Some(all) = open.said.repeats.as_ref() else {
        return loading();
    };
    div()
        .child(repeats(shell, open, all, cx))
        .child(once(shell, open, cx))
        .child(quota(open, all.resume_on_reset, cx))
}

fn repeats(shell: &Shell, open: &Open, all: &ProjectRepeats, cx: &mut Context<Shell>) -> Div {
    let form = open.form.as_ref();
    let add = button_with_icon(
        "sheet-add-repeat",
        AppIcon::Plus,
        tr("ui.sheet.repeats.new"),
        BtnKind::Secondary,
    );
    let add = if form.is_some() {
        disabled(add)
    } else {
        add.on_click(cx.listener(|this, _, window, cx| repeat_form::start(this, None, window, cx)))
    };
    let mut part = parts::part(parts::title_with(tr("ui.sheet.repeats"), add));
    if let Some(form) = form.filter(|form| form.is_new()) {
        part = part.child(repeat_form::render(shell, open, form, cx));
    }
    if all.repeats.is_empty() {
        let empty = form.is_none();
        return part.children(empty.then(|| parts::nothing(tr("ui.sheet.repeats.none"))));
    }
    for view in &all.repeats {
        let edited = form.filter(|form| form.is_of(&view.repeat.id));
        part = part.child(match edited {
            Some(form) => repeat_form::render(shell, open, form, cx),
            None => repeat_line(open, view, cx),
        });
    }
    part.child(muted(tr("ui.sheet.repeats.help")))
}

fn repeat_line(open: &Open, view: &RepeatView, cx: &mut Context<Shell>) -> Div {
    let repeat = &view.repeat;
    let id = repeat.id.clone();
    let named = [("name", repeat.draft.title.clone())];
    let key = |what: &str| SharedString::from(format!("sheet-{what}-{id}"));
    if open.ask == Some(Ask::RemoveRepeat(id.clone())) {
        return ask_remove(open, repeat.draft.title.clone(), id, cx);
    }
    let last = last_words(view).map(|words| {
        let task = repeat.last_task.clone();
        let link = div()
            .id(key("last"))
            .flex_none()
            .px_1()
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(words);
        match task {
            Some(task) => focusable(
                link.cursor_pointer()
                    .role(Role::Link)
                    .hover(|s| s.underline())
                    .on_click(
                        cx.listener(move |this, _, window, cx| show_task(this, &task, window, cx)),
                    ),
            ),
            None => link,
        }
    });
    let started = id.clone();
    let start = icon_button(
        key("start"),
        AppIcon::Play,
        tr("ui.sheet.repeat.start"),
        IconBtnKind::Ghost,
    );
    let start = parts::when_free(
        start,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            let what = SheetChange::StartRepeat(started.clone());
            change(this, what, window, cx, |shell, made, _, _| {
                super::say_not_started(shell, made.launch_error);
            })
        }),
    );
    let (held, paused) = (id.clone(), !repeat.paused);
    // Written in full when paused: the sign of "resume" is the one of "launch now".
    let pause = if repeat.paused {
        let label = tr("ui.sheet.repeat.resume");
        button(key("pause"), label, BtnKind::Secondary)
    } else {
        let label = tr("ui.sheet.repeat.pause");
        icon_button(key("pause"), AppIcon::Pause, label, IconBtnKind::Ghost)
    };
    let pause = parts::when_free(
        pause,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            let id = held.clone();
            simply(this, SheetChange::PauseRepeat { id, paused }, window, cx)
        }),
    );
    let edited = repeat.clone();
    let edit = icon_button(
        key("edit-repeat"),
        AppIcon::Edit,
        trf("ui.sheet.repeat.edit", &named),
        IconBtnKind::Ghost,
    )
    .on_click(
        cx.listener(move |this, _, window, cx| repeat_form::start(this, Some(&edited), window, cx)),
    );
    let removed = id.clone();
    let remove = icon_button(
        key("remove-repeat"),
        AppIcon::Trash,
        trf("ui.sheet.repeat.remove", &named),
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        if let Some(open) = this.sheets.open.as_mut() {
            open.ask = Some(Ask::RemoveRepeat(removed.clone()));
        }
        cx.notify();
    }));
    let trouble = trouble_words(repeat).map(|(text, bad)| {
        div()
            .w_full()
            .pl(px(46.))
            .text_size(theme::text_secondary())
            .text_color(c(if bad {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            }))
            .child(text)
    });
    let sign = parts::sign(AppIcon::Loop, false).when(repeat.paused, |s| s.opacity(FADED));
    parts::line(false)
        .child(sign)
        .child(parts::words(repeat.draft.title.clone(), when_words(repeat)))
        .children(last)
        .child(
            parts::buttons()
                .child(start)
                .child(pause)
                .child(edit)
                .child(remove),
        )
        .children(trouble)
}

fn ask_remove(open: &Open, title: String, id: String, cx: &mut Context<Shell>) -> Div {
    let cancel = button("sheet-remove-no", tr("ui.sheet.cancel"), BtnKind::Secondary).on_click(
        cx.listener(|this, _, _, cx| {
            if let Some(open) = this.sheets.open.as_mut() {
                open.ask = None;
            }
            cx.notify();
        }),
    );
    let go = button(
        "sheet-remove-yes",
        tr("ui.sheet.repeat.remove.yes"),
        BtnKind::Danger,
    );
    let go = parts::when_free(
        go,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            simply(this, SheetChange::RemoveRepeat(id.clone()), window, cx)
        }),
    );
    parts::line(false)
        .border_color(c(theme::DANGER_BORDER))
        .child(parts::words(title, tr("ui.sheet.repeat.remove.ask")))
        .child(parts::buttons().child(cancel).child(go))
}

/// The tasks of the project launched once, at a date.
fn once(shell: &Shell, open: &Open, cx: &mut Context<Shell>) -> Div {
    let scene = shell.store.scene();
    let planned = scene.tasks.iter().filter(|task| {
        let here = task.projects.contains(&open.project);
        here && task.closed_at.is_none() && task.scheduled.is_some()
    });
    let mut planned: Vec<&BoardTask> = planned.collect();
    planned.sort_by_key(|task| task.scheduled.as_ref().map(|planned| planned.at));
    let part = parts::part(parts::title(tr("ui.sheet.once")));
    if planned.is_empty() {
        return part.child(muted(tr("ui.sheet.once.none")));
    }
    part.children(planned.into_iter().map(|task| {
        let when = task.scheduled.as_ref().map(|p| scheduled_when(p.at));
        let id = task.id.clone();
        let open = button(
            SharedString::from(format!("sheet-once-{id}")),
            tr("ui.sheet.once.change"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, window, cx| show_task(this, &id, window, cx)));
        parts::line(false)
            .child(parts::sign(AppIcon::Clock, false))
            .child(parts::words(task.title.clone(), when.unwrap_or_default()))
            .child(open)
    }))
}

fn quota(open: &Open, on: bool, cx: &mut Context<Shell>) -> Div {
    let label = tr("ui.sheet.quota.resume");
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(label.clone())
        .child(muted(tr("ui.sheet.quota.help")));
    let tick = checkbox::tick("sheet-resume", label, on)
        .gap_3()
        .px(px(14.))
        .py_3()
        .child(words);
    let tick = parts::when_free(
        tick,
        open.busy,
        cx.listener(move |this, _, window, cx| {
            simply(this, SheetChange::ResumeOnReset(!on), window, cx)
        }),
    );
    parts::part(parts::title(tr("ui.sheet.quota"))).child(card().child(tick))
}
