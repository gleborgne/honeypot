//! The buttons of a review in the head of a task: ask for one, with the window that says who reads
//! what, start it again, stop it, and come back to it from the conversation.

use gpui_kit::base::FocusTrapElement;
use gpui_kit::*;
use honeypot_core::{RoleModel, TaskId};

use super::{Act, call, gate, offer, show_talk, shows_talk, state_of};
use crate::app::Shell;
use crate::screens::cut_notice;
use crate::screens::pickers::{self, Menu};
use honeypot_client::ReviewOffer;
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::{self as model, Ask, AskForm, ScopeChoice, Standing};

/// The width of the window.
const WIDTH: f32 = 400.;
/// As high as the squares beside it.
const HIGH: f32 = 36.;

/// What the human can do on the review of this task, before the actions on the run.
/// `small`: the head has no room for the words of "Ask for a review".
pub fn head_buttons(
    shell: &Shell,
    task: &BoardTask,
    small: bool,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut all = Vec::new();
    // Its machine does not answer: no order would reach it.
    if shell.store.silent_place(&task.id).is_some() {
        return all;
    }
    let cut = shell.store.cut_for(&task.id).is_some();
    if shows_talk(shell, &task.id) && super::pane(shell, task).is_some() {
        let id = task.id.clone();
        let back = button_with_icon(
            "review-shown",
            AppIcon::AskReview,
            tr("ui.agent_review.talk.back"),
            BtnKind::Secondary,
        )
        .h(px(HIGH))
        .on_click(cx.listener(move |shell, _, _, cx| show_talk(shell, &id, false, cx)));
        all.push(back.into_any_element());
    }
    let offer = offer(shell, &task.id);
    let gate = gate(shell, task, offer.as_ref());
    if model::standing(task, gate.as_ref()) == Some(Standing::Running) {
        let stop = cut_notice::still("review-stop-cut", stop(shell, task, cx), cut);
        all.push(stop.into_any_element());
    }
    if let Some(ask) = model::ask_button(task, offer.as_ref(), gate.as_ref()) {
        let (busy, failed) = state_of(shell, &task.id, Act::Start);
        let open = matches!(shell.open_menu, Some(Menu::AskReview { .. }));
        let label = match busy {
            true => tr("ui.agent_review.starting"),
            false => ask.label.into(),
        };
        // Refused with no window to say it in: the button says why.
        let why = ask.problem.clone().map(SharedString::from).or(failed);
        let why = why.filter(|_| !open);
        let mut button = match small {
            true => {
                let lines = std::iter::once(label).chain(why).collect();
                square_button("ask-review", ask.icon, lines, SquareKind::Outline).size(px(HIGH))
            }
            false => {
                let button = button_with_icon("ask-review", ask.icon, label, BtnKind::Secondary);
                match why {
                    Some(why) => with_tooltip(button.h(px(HIGH)), why),
                    None => button.h(px(HIGH)),
                }
            }
        };
        if ask.again.is_none() {
            button = button.aria_expanded(open);
        }
        if open {
            button = button
                .bg(c(theme::SURFACE_MUTED))
                .border_color(c(theme::TEXT));
        }
        let id = task.id.clone();
        let button = match (ask.problem.is_some() || busy, ask.again.clone()) {
            (true, _) => disabled(button),
            (false, Some(form)) => button.on_click(cx.listener(move |shell, _, window, cx| {
                start(shell, &id, form.clone(), window, cx);
            })),
            (false, None) => button.on_click(cx.listener(|shell, _, window, cx| {
                open_window(shell, window, cx);
            })),
        };
        let window = (offer.filter(|_| open && ask.again.is_none()))
            .map(|offer| place(self::window(shell, task, &offer, cx)));
        let button = cut_notice::still("review-ask-cut", button, cut);
        all.push(
            div()
                .relative()
                .flex_none()
                .child(button)
                .children(window)
                .into_any_element(),
        );
    }
    all
}

/// Opens or closes the window, with the keyboard in it.
pub(super) fn open_window(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let open = matches!(shell.open_menu, Some(Menu::AskReview { .. }));
    shell.open_menu = (!open).then_some(Menu::AskReview { models: false });
    if !open {
        shell.agent_review.focus.focus(window, cx);
    }
    cx.notify();
}

/// Under its button, inside the window of the app.
fn place(content: AnyElement) -> Div {
    div()
        .absolute()
        .right_0()
        .top(px(HIGH + 8.))
        // Over the head of the task, whose words may be white.
        .text_color(c(theme::TEXT))
        .child(deferred(
            anchored()
                .anchor(Anchor::TopRight)
                .snap_to_window_with_margin(px(8.))
                .child(content),
        ))
}

fn stop(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (busy, failed) = state_of(shell, &task.id, Act::Stop);
    let label = match busy {
        true => tr("ui.agent_review.stopping"),
        false => model::stop_label().into(),
    };
    let lines = std::iter::once(label).chain(failed).collect();
    let button =
        square_button("stop-review", AppIcon::Stop, lines, SquareKind::Head).size(px(HIGH));
    if busy {
        return disabled(button);
    }
    let Some(review) = task.agent_review.as_ref() else {
        return disabled(button);
    };
    let (id, shown) = (task.id.clone(), review.execution.clone());
    button.on_click(cx.listener(move |shell, _, window, cx| {
        let shown = shown.clone();
        call(
            shell,
            &id,
            Act::Stop,
            window,
            cx,
            move |client, task| client.stop_agent_review(task, &shown),
            |_, _, _, _, _| {},
        );
    }))
}

fn start(
    shell: &mut Shell,
    task: &TaskId,
    form: AskForm,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    call(
        shell,
        task,
        Act::Start,
        window,
        cx,
        move |client, task| client.start_agent_review(task, form.model.as_ref(), form.scope),
        |shell, task, _, _, _| {
            if matches!(shell.open_menu, Some(Menu::AskReview { .. })) {
                shell.open_menu = None;
            }
            // What was chosen for the last one says nothing of this one.
            let kept = shell.agent_review.of_mut(task);
            (kept.ticks, kept.reason, kept.talk) = (None, None, false);
        },
    );
}

fn window(
    shell: &Shell,
    task: &BoardTask,
    offer: &ReviewOffer,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let none = AskForm::default();
    let kept = shell.agent_review.of(&task.id);
    let form = kept.map_or(&none, |kept| &kept.form);
    let ask = model::ask(task, offer, form);
    let (busy, failed) = state_of(shell, &task.id, Act::Start);
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::text_lead())
                .font_weight(FontWeight::SEMIBOLD)
                .child(ask.title.clone()),
        )
        .child(
            icon_button(
                "ask-review-close",
                AppIcon::Close,
                ask.close.clone(),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.open_menu = None;
                cx.notify();
            })),
        );
    let lead = div()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(ask.lead.clone());
    let scopes = div()
        .id("ask-review-scope")
        .role(Role::RadioGroup)
        .aria_label(ask.scope_label.clone())
        .flex()
        .flex_col()
        .gap_1()
        .children(ask.scopes.iter().map(|one| scope(&task.id, one, cx)));
    let cost = div()
        .flex()
        .flex_col()
        .gap_1()
        .pt(px(12.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .children(ask.fallback.clone().map(|text| div().child(text)))
        .child(ask.cost.clone());
    let why = ask.problem.clone().map(SharedString::from).or(failed);
    let refused = why.map(|why| {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(why)
    });
    let label = match busy {
        true => tr("ui.agent_review.starting"),
        false => ask.start.clone().into(),
    };
    let go = card_button(button("ask-review-start", label, BtnKind::Primary));
    let go = if busy || ask.problem.is_some() {
        disabled_primary(go)
    } else {
        let (id, form) = (task.id.clone(), ask.form.clone());
        go.on_click(cx.listener(move |shell, _, window, cx| {
            start(shell, &id, form.clone(), window, cx);
        }))
    };
    let cancel = card_button(button(
        "ask-review-cancel",
        ask.cancel.clone(),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.open_menu = None;
        cx.notify();
    }));
    div()
        .id("ask-review-window")
        .role(Role::Dialog)
        .aria_label(ask.title.clone())
        .occlude()
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .gap_3()
        .px(px(18.))
        .py_4()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER))
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
        .child(head)
        .child(lead)
        .child(agent(shell, &task.id, &ask, cx))
        .child(scopes)
        .child(cost)
        .children(refused)
        .child(div().flex().gap_2().child(go).child(cancel))
        .focus_trap("ask-review-window", &shell.agent_review.focus)
        .into_any_element()
}

/// The model, and the list of the ones that can review.
fn agent(shell: &Shell, task: &TaskId, ask: &Ask, cx: &mut Context<Shell>) -> Div {
    let open = shell.open_menu == Some(Menu::AskReview { models: true });
    let picker = pickers::select(
        "ask-review-model",
        ask.model_label.clone().into(),
        ask.model.clone(),
        open,
    )
    .h(px(32.))
    .track_focus(&shell.agent_review.models.button)
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.open_menu = Some(Menu::AskReview { models: !open });
        if !open {
            let first = shell.agent_review.models.first.clone();
            window.focus(&first, cx);
        }
        cx.notify();
    }));
    let keys = shell.agent_review.models.clone();
    let start = ask.models.iter().position(|one| one.chosen);
    let start = start.unwrap_or_default();
    let list = open.then(|| {
        let rows = ask.models.iter().enumerate().map(|(n, one)| {
            let (task, picked) = (task.clone(), one.model.clone());
            let row = pickers::menu_row(
                format!("ask-review-model-{n}"),
                one.name.clone(),
                one.note.clone().unwrap_or_default(),
                one.chosen,
            );
            keys.row(n, start, row)
                .on_click(cx.listener(move |shell, _, window, cx| {
                    pick_model(shell, &task, picked.clone(), window, cx);
                }))
        });
        let menu = pickers::menu_box("ask-review-models").children(rows);
        pickers::below(keys.list(menu, cx), true).top(px(38.))
    });
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex_1().child(ask.model_label.clone()))
        .child(
            div()
                .relative()
                .min_w_0()
                .max_w(px(260.))
                .child(picker)
                .children(list),
        )
}

fn pick_model(
    shell: &mut Shell,
    task: &TaskId,
    model: RoleModel,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.agent_review.of_mut(task).form.model = Some(model);
    shell.open_menu = Some(Menu::AskReview { models: false });
    let button = shell.agent_review.models.button.clone();
    window.focus(&button, cx);
    cx.notify();
}

fn scope(task: &TaskId, one: &ScopeChoice, cx: &mut Context<Shell>) -> Stateful<Div> {
    let edge = if one.chosen {
        theme::TEXT
    } else {
        theme::BORDER_STRONG
    };
    let round = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .mt(px(3.))
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(c(edge))
        .bg(c(theme::SURFACE))
        .children((one.chosen).then(|| div().size(px(8.)).rounded_full().bg(c(theme::TEXT))));
    let (task, scope) = (task.clone(), one.scope);
    focusable(
        div()
            .id(SharedString::from(format!("ask-review-{scope:?}")))
            .flex()
            .items_start()
            .gap(px(10.))
            .py_1()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_label(format!("{}. {}", one.title, one.detail))
            .aria_toggled(if one.chosen {
                Toggled::True
            } else {
                Toggled::False
            }),
    )
    .child(round)
    .child(
        div()
            .flex_1()
            .min_w_0()
            .child(div().child(one.title.clone()))
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(one.detail.clone()),
            ),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.agent_review.of_mut(&task).form.scope = scope;
        cx.notify();
    }))
}
