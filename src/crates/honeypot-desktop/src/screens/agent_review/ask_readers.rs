//! The agents of a review, in the window that asks for it: one line for each, with the program, the
//! model and the effort it runs on.

use gpui_kit::*;
use honeypot_core::{HarnessKind, RoleModel, TaskId};

use crate::app::Shell;
use crate::harness_models;
use crate::screens::pickers::{self, AskList, AskPart, Menu};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::agent_review::Ask;
use honeypot_view::engine_choice::{effort_choices, effort_key, offers};
use honeypot_view::gauge::harness_name;

/// One line of an open list.
struct Choice {
    name: SharedString,
    hint: String,
    chosen: bool,
    /// What the agent runs on once it is picked.
    model: RoleModel,
}

/// The lines, then the button that adds one.
pub(super) fn readers(shell: &Shell, task: &TaskId, ask: &Ask, cx: &mut Context<Shell>) -> Div {
    let rows = (0..ask.readers.len()).map(|n| row(shell, task, ask, n, cx));
    let rows: Vec<Div> = rows.collect();
    let add = ask.next.clone().map(|next| {
        let (task, readers) = (task.clone(), ask.readers.clone());
        let add = button_with_icon(
            "ask-review-add",
            AppIcon::Plus,
            ask.add.clone(),
            BtnKind::Ghost,
        );
        div()
            .flex()
            .child(add.on_click(cx.listener(move |shell, _, _, cx| {
                let mut readers = readers.clone();
                readers.push(next.clone());
                set(shell, &task, readers, cx);
            })))
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(section_label(ask.model_label.clone()))
        .children(rows)
        .children(add)
}

fn row(shell: &Shell, task: &TaskId, ask: &Ask, n: usize, cx: &mut Context<Shell>) -> Div {
    let model = &ask.readers[n];
    harness_models::ensure(&model.harness.to_string(), cx);
    let part = |of, cx: &mut Context<Shell>| {
        div()
            .flex_1()
            .min_w_0()
            .child(select(shell, task, ask, AskList { reader: n, of }, cx))
    };
    let mut row = div()
        .flex()
        .items_center()
        .gap_2()
        .child(part(AskPart::Harness, cx))
        .child(part(AskPart::Model, cx))
        .child(part(AskPart::Effort, cx));
    if ask.readers.len() > 1 {
        let (task, readers) = (task.clone(), ask.readers.clone());
        row = row.child(
            icon_button(
                SharedString::from(format!("ask-review-remove-{n}")),
                AppIcon::Close,
                tr("ui.agent_review.window.remove"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                let mut readers = readers.clone();
                readers.remove(n);
                set(shell, &task, readers, cx);
            })),
        );
    }
    row
}

/// One thing an agent runs on, and its list when it is open.
fn select(shell: &Shell, task: &TaskId, ask: &Ask, at: AskList, cx: &mut Context<Shell>) -> Div {
    let open = shell.open_menu == Some(Menu::AskReview { list: Some(at) });
    let choices = choices(ask, at);
    let label = tr(match at.of {
        AskPart::Harness => "ui.agent_review.window.harness",
        AskPart::Model => "ui.catalog.models.choose",
        AskPart::Effort => "ui.agent_review.window.effort",
    });
    let start = choices.iter().position(|one| one.chosen);
    let value = start.map(|n| choices[n].name.clone()).unwrap_or_default();
    let start = start.unwrap_or_default();
    let harness = ask.readers[at.reader].harness.to_string();
    let mut field = pickers::select(
        SharedString::from(format!("ask-review-{:?}-{}", at.of, at.reader)),
        label,
        value,
        open,
    )
    .w_full();
    if open {
        field = field.track_focus(&shell.agent_review.models.button);
    }
    let field = field.on_click(cx.listener(move |shell, _, window, cx| {
        if at.of != AskPart::Harness {
            harness_models::refresh(&harness, cx);
        }
        let list = (!open).then_some(at);
        shell.open_menu = Some(Menu::AskReview { list });
        if !open {
            let first = shell.agent_review.models.first.clone();
            window.focus(&first, cx);
        }
        cx.notify();
    }));
    let keys = shell.agent_review.models.clone();
    let list = open.then(|| {
        let rows = choices.into_iter().enumerate().map(|(n, one)| {
            let (task, readers) = (task.clone(), ask.readers.clone());
            let id = format!("ask-review-choice-{n}");
            let row = pickers::menu_row(id, one.name.to_string(), one.hint, one.chosen);
            keys.row(n, start, row)
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let mut readers = readers.clone();
                    readers[at.reader] = one.model.clone();
                    set(shell, &task, readers, cx);
                    // The keyboard stays in the window.
                    shell.agent_review.focus.focus(window, cx);
                }))
        });
        let menu = pickers::menu_box("ask-review-list").children(rows.collect::<Vec<_>>());
        pickers::below(keys.list(menu, cx), at.of == AskPart::Effort)
    });
    div().relative().child(field).children(list)
}

fn set(shell: &mut Shell, task: &TaskId, readers: Vec<RoleModel>, cx: &mut Context<Shell>) {
    shell.agent_review.of_mut(task).form.readers = readers;
    shell.open_menu = Some(Menu::AskReview { list: None });
    cx.notify();
}

fn choices(ask: &Ask, at: AskList) -> Vec<Choice> {
    let now = &ask.readers[at.reader];
    match at.of {
        AskPart::Harness => harnesses(ask, now),
        AskPart::Model => models(ask, now),
        AskPart::Effort => efforts(now),
    }
}

fn harnesses(ask: &Ask, now: &RoleModel) -> Vec<Choice> {
    let choice = |harness: &HarnessKind| {
        // What an agent of this program already runs on, rather than a default nobody chose.
        let known = ask.models.iter().map(|m| &m.model);
        let known = known.clone().find(|m| m.harness == *harness);
        let chosen = *harness == now.harness;
        Choice {
            name: harness_name(*harness).into(),
            hint: String::new(),
            chosen,
            model: match known {
                Some(model) if !chosen => model.clone(),
                _ => now.clone(),
            },
        }
    };
    ask.harnesses.iter().map(choice).collect()
}

/// The models the program says it has, and those the agents run on.
fn models(ask: &Ask, now: &RoleModel) -> Vec<Choice> {
    let list = harness_models::list(&now.harness.to_string());
    let list = list.as_deref();
    let on = |id: Option<String>| {
        let effort = now.effort.clone();
        let named = id.as_deref().unwrap_or_default();
        RoleModel {
            harness: now.harness,
            effort: effort.filter(|effort| offers(list, named, Some(effort))),
            model: id,
        }
    };
    let current = now.model.as_deref();
    let same = |id: &str| match (list, current) {
        (Some(list), Some(current)) => {
            id == current || list.find(current).is_some_and(|m| m.id == id)
        }
        (_, current) => current == Some(id),
    };
    let default = list.and_then(|l| l.default.as_ref());
    let mut found = vec![Choice {
        name: tr("ui.catalog.models.default"),
        hint: default.map(|m| m.name.clone()).unwrap_or_default(),
        chosen: current.is_none(),
        model: on(None),
    }];
    for model in list.into_iter().flat_map(|l| &l.models) {
        found.push(Choice {
            name: model.name.clone().into(),
            hint: if model.id == model.name {
                String::new()
            } else {
                model.id.clone()
            },
            chosen: same(&model.id),
            model: on(Some(model.id.clone())),
        });
    }
    let of_agents = ask.models.iter().filter(|m| m.model.harness == now.harness);
    for name in of_agents.filter_map(|m| m.model.model.clone()) {
        let known = list.is_some_and(|l| l.find(&name).is_some());
        if !known
            && !found
                .iter()
                .any(|one| one.model.model.as_ref() == Some(&name))
        {
            found.push(Choice {
                name: name.clone().into(),
                hint: String::new(),
                chosen: current == Some(name.as_str()),
                model: on(Some(name)),
            });
        }
    }
    found
}

fn efforts(now: &RoleModel) -> Vec<Choice> {
    let list = harness_models::list(&now.harness.to_string());
    let model = now.model.as_deref().unwrap_or_default();
    let levels = effort_choices(list.as_deref(), model, now.effort.as_deref()).levels;
    let choice = |effort: Option<String>| Choice {
        name: match effort.as_deref() {
            None => tr("ui.catalog.effort.default"),
            Some(level) => effort_key(level).map_or_else(|| level.to_owned().into(), tr),
        },
        hint: String::new(),
        chosen: effort == now.effort,
        model: RoleModel {
            effort,
            ..now.clone()
        },
    };
    let levels = levels.into_iter().map(Some);
    std::iter::once(None).chain(levels).map(choice).collect()
}
