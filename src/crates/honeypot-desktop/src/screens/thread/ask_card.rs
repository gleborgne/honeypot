//! What an agent asks: the question, who asks it, the answers it offers and room for another one.
//! Yellow, like all that waits for the human. In a page wide enough, a question that can wait takes
//! one line.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use honeypot_core::{AgentRef, RequestId};

use super::{open_tab, page_parts::column, spoken::spoken};
use crate::app::{CloseDialog, Shell};
use crate::dictation;
use crate::screens::decisions::{self, sending};
use crate::screens::{cut_notice, machine_notice};
use honeypot_client::{Answer, Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::RequestHead;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, question_parts, report_offer, result_document};
use honeypot_view::viewmodel::{self, Choice, decision_choices, quick_review_of};

/// Only the waiting list offers a way to hide a non-blocking request.
#[derive(Default)]
pub(super) struct Layout {
    pub(super) on_lines: bool,
    pub(super) close: Option<Stateful<Div>>,
}

/// A question of the conversation.
pub(super) struct Ask {
    pub(super) id: String,
    pub(super) request: RequestId,
    pub(super) prompt: String,
    pub(super) options: Vec<String>,
    pub(super) from: Option<AgentRef>,
    /// Until when the concierge looks for the answer.
    pub(super) concierge: Option<String>,
    /// Nothing goes on without the answer.
    pub(super) held: bool,
}

/// The card of what waits, with its title: "Your turn", or "To decide".
pub(super) fn frame(held: bool) -> Div {
    request_frame(held, None, None)
}

fn request_frame(held: bool, by: Option<Div>, close: Option<Stateful<Div>>) -> Div {
    let head = RequestHead::of(held);
    div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap_2()
        .px_4()
        .py(px(14.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::HONEY))
        .bg(c(theme::YOUR_TURN_BG))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .flex_wrap()
                        .items_baseline()
                        .justify_between()
                        .gap_x_3()
                        .child(by.unwrap_or_else(|| small().child(head.title)))
                        .child(small().font_weight(FontWeight::SEMIBOLD).child(head.detail)),
                )
                .children(close),
        )
}

/// A question or a report can be a whole paragraph. The frame already signals priority.
fn asked(words: impl Styled + IntoElement) -> impl IntoElement {
    words
        .font_family(theme::sans())
        .text_size(theme::text_body())
        .font_weight(FontWeight::NORMAL)
        .line_height(relative(1.45))
}

/// A small text, that stays readable over yellow.
pub(super) fn small() -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_STRONG_MUTED))
}

/// What can wait, on one line: the question, its answers at the right, and under it what explains
/// it, in small.
pub(super) fn one_line(
    sign: impl IntoElement,
    head: impl Styled + IntoElement,
    answers: impl IntoElement,
    under: Option<Div>,
) -> Div {
    let line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_2()
        .w_full()
        .child(
            div()
                .flex()
                .flex_1()
                .min_w(px(260.))
                .items_center()
                .gap_2()
                .child(sign)
                .child(head.min_w_0()),
        )
        .child(answers);
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap_1()
        .pl_4()
        .pr(px(10.))
        .py(px(9.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::YOUR_TURN_BORDER))
        .bg(c(theme::YOUR_TURN_BG))
        .child(line)
        // Under the words of the question, not under its sign.
        .children(under.map(|under| under.pl(px(ICON + 8.))))
}

/// `on_lines`: the page has the room for one line each.
pub(super) fn question(
    shell: &Shell,
    ask: Ask,
    layout: Layout,
    alerts: &[Decision],
    cx: &mut Context<Shell>,
) -> Div {
    let (head, rest) = question_parts(&ask.prompt);
    let held = ask.held && ask.concierge.is_none();
    let key = ask.request.to_string();
    let field = reply_field(shell, &ask.request, cx);
    if layout.on_lines
        && alerts.is_empty()
        && !held
        && ask.concierge.is_none()
        && model::fits_one_line(&head, &rest, &ask.options)
    {
        let head = selectable(format!("ask-head-{}", ask.id), head);
        let why = (!rest.is_empty())
            .then(|| small().child(selectable(format!("ask-why-{}", ask.id), rest)));
        return one_line(
            icon(AppIcon::Asking, ICON),
            head,
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(answers(shell, &ask, cx))
                .children(layout.close),
            why,
        )
        .children(sending::failed_line(shell, &key))
        .children(field);
    }
    let by = ask
        .from
        .as_ref()
        .map(|agent| asked_by(shell, &ask.id, agent, cx));
    let (lines, actions) = decisions::alert_lines(alerts, false, cx);
    let mut by = by;
    let heading = if alerts.is_empty() { None } else { by.take() };
    request_frame(held, heading, layout.close)
        .child(asked(selectable(format!("ask-head-{}", ask.id), head)))
        .children((!rest.is_empty()).then(|| {
            div()
                .w_full()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(spoken(shell, format!("ask-{}", ask.id), &rest, cx))
        }))
        .children(by)
        .children(lines)
        .children(sending::failed_line(shell, &key))
        .child(with_actions(answers(shell, &ask, cx), actions))
        .children(field)
        .children(
            ask.concierge
                .clone()
                .map(|until| small().child(trf("ui.thread.held", &[("time", until)]))),
        )
}

/// "Asked by Dev": a click opens its work.
fn asked_by(shell: &Shell, id: &str, agent: &AgentRef, cx: &mut Context<Shell>) -> Div {
    let name = model::agent_title(&shell.thread.runs, agent);
    let text = trf("ui.thread.ask.by", &[("agent", name)]);
    let agent = agent.clone();
    let link = div()
        .id(SharedString::from(format!("ask-from-{id}")))
        .min_w_0()
        .truncate()
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(text.clone())
        .hover(|s| s.underline())
        .on_click(cx.listener(move |this, _, _, cx| {
            open_tab(this, Tab::Agent(agent.clone()), cx);
        }));
    small().flex().child(focusable(link).child(text))
}

/// The answers offered, then "Answer otherwise". No dark button: nothing says which one is right.
fn answers(shell: &Shell, ask: &Ask, cx: &mut Context<Shell>) -> Div {
    let key = ask.request.to_string();
    if let Some(line) = sending::busy_line(shell, &key) {
        return line;
    }
    if machine_notice::open_is_silent(shell) {
        return small().child(tr("ui.machines.thread.answer_later"));
    }
    let mut row = div().flex().flex_wrap().items_center().min_w_0().gap_2();
    for (ix, option) in ask.options.iter().enumerate() {
        let (request, reply) = (ask.request.clone(), option.clone());
        row = row.child(
            low(button(
                SharedString::from(format!("option-{}-{ix}", ask.id)),
                option.clone(),
                BtnKind::Secondary,
            ))
            // A long answer is read whole.
            .h_auto()
            .min_h(px(28.))
            .py(px(3.))
            .flex_shrink_1()
            .whitespace_normal()
            .font_weight(FontWeight::SEMIBOLD)
            .on_click(cx.listener(move |this, _, window, cx| {
                decisions::answer(this, &request, Answer::Reply(reply.clone()), window, cx);
            })),
        );
    }
    let request = ask.request.clone();
    let open = shell.decisions.is_replying(&key);
    let id = SharedString::from(format!("otherwise-{}", ask.id));
    // Without a ready answer, writing one is the gesture, not another way.
    let other = if ask.options.is_empty() {
        low(button(id, tr("ui.thread.ask.reply"), BtnKind::Secondary))
    } else {
        low(button(id, tr("ui.thread.ask.other"), BtnKind::Ghost))
            .px_2()
            .border_color(gpui_kit::transparent_black())
    };
    let row = row.child(other.aria_expanded(open).on_click(cx.listener(
        move |this, _, window, cx| {
            decisions::toggle_reply(this, &request, window, cx);
        },
    )));
    still(shell, &key, row)
}

/// The buttons of a card, and why they do nothing while HoneyPot does not answer.
fn still(shell: &Shell, key: &str, buttons: Div) -> Div {
    let cut = cut_notice::open_cut(shell).is_some();
    let why = cut.then(|| small().child(cut_notice::refused()));
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1p5()
        .child(cut_notice::still(format!("cut-{key}"), buttons, cut))
        .children(why)
}

/// The field of "Answer otherwise", once it is asked for. Escape folds it, its words are kept.
fn reply_field(shell: &Shell, request: &RequestId, cx: &mut Context<Shell>) -> Option<Div> {
    let key = request.to_string();
    let quiet = cut_notice::open_cut(shell).is_some();
    if quiet || !shell.decisions.is_replying(&key) || sending::is_busy(shell, &key) {
        return None;
    }
    let input = shell.decisions.reply(&key)?;
    let (send, fold) = (request.clone(), request.clone());
    Some(
        div()
            .flex()
            .w_full()
            .gap_2()
            .pt_1()
            .on_action(cx.listener(move |this, _: &CloseDialog, window, cx| {
                decisions::toggle_reply(this, &fold, window, cx);
            }))
            .child(div().flex_1().min_w_0().child(dictation::beside(
                &input,
                Input::new(&input),
                cx,
            )))
            .child(
                button_with_icon(
                    SharedString::from(format!("reply-{key}")),
                    AppIcon::Send,
                    tr("ui.inbox.reply.send"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    decisions::send_reply(this, &send, window, cx);
                })),
            ),
    )
}

fn with_actions(buttons: Div, actions: Option<Div>) -> Div {
    match actions {
        Some(actions) => div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(buttons)
            .child(actions),
        None => buttons,
    }
}

/// The card of a permission, of a review, of a plan, of a failed step.
pub(super) fn decision_view(
    shell: &mut Shell,
    decision: &Decision,
    held: bool,
    close: Option<Stateful<Div>>,
    alerts: &[Decision],
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if matches!(decision.body, DecisionBody::TaskProposal { .. }) {
        // Its card has no place for the alerts: they keep their own, under it.
        return div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                decisions::decision_card(shell, decision, window, cx)
                    .flex_row()
                    .items_start()
                    .children(close),
            )
            .children((!alerts.is_empty()).then(|| decisions::alerts_card(alerts, cx)))
            .into_any_element();
    }
    let kind = viewmodel::decision_kind(decision);
    let (lines, actions) = decisions::alert_lines(
        alerts,
        matches!(decision.body, DecisionBody::DiffReview { .. }),
        cx,
    );
    if let DecisionBody::DiffReview { summary, .. } = &decision.body {
        let rule = quick_review_of(&decision.body);
        let title = if rule.as_ref().is_some_and(|rule| rule.is_blocked()) {
            tr("ui.review.override.title")
        } else if decisions::is_unchanged(decision) {
            shell
                .store
                .board_task(&decision.task)
                .map(|task| honeypot_view::board::synthesis::review(task, decision))
                .unwrap_or_else(|| honeypot_i18n::tr("ui.board.say.result"))
                .into()
        } else {
            tr("ui.board.say.review")
        };
        // The words of the gate name the file of the changes, and there are none.
        let summary = match decisions::is_unchanged(decision) {
            true => String::new(),
            false => summary.trim().to_owned(),
        };
        let card = match rule {
            Some(viewmodel::QuickReview::Blocked { sentence }) if !alerts.is_empty() => {
                request_frame(held, Some(small().child(title)), close)
                    .gap_3()
                    .p_5()
                    .child(
                        div()
                            .font_family(theme::display())
                            .text_size(theme::text_headline())
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(sentence),
                    )
            }
            _ => request_frame(held, None, close)
                .child(asked(selectable(
                    format!("review-text-{}", decision.id),
                    title,
                )))
                .children(decisions::review_notice(shell, decision)),
        };
        return card
            .children(
                (!summary.is_empty())
                    .then(|| selectable(format!("review-summary-{}", decision.id), summary)),
            )
            .children(sending::failed_line(shell, decision.id.as_str()))
            .children(lines)
            .child(with_actions(review_buttons(shell, decision, cx), actions))
            .into_any_element();
    }
    // The task is the page itself: only what is asked, by whom and where.
    let mut meta = vec![tr(kind.label_key()).to_string()];
    meta.extend(
        decisions::agent_of(decision)
            .map(|agent| trf("ui.inbox.by", &[("agent", agent)]).to_string()),
    );
    meta.extend(Some(decision.step.to_string()).filter(|step| !step.trim().is_empty()));
    let body = decisions::decision_body(shell, decision, lines, window, cx);
    request_frame(held, None, close)
        .child(small().child(meta.join(" · ")))
        .child(body)
        .children(actions)
        .into_any_element()
}

pub(super) fn review_buttons(shell: &Shell, decision: &Decision, cx: &mut Context<Shell>) -> Div {
    if let Some(line) = sending::busy_line(shell, decision.id.as_str()) {
        return line;
    }
    let mut row = div().flex().flex_wrap().w_full().gap_2();
    let choices = decision_choices(&decision.body).into_iter();
    // Without a document, the result is the conversation on this very page.
    let card = shell.store.board_task(&decision.task);
    let reads = card.is_some_and(|task| {
        result_document(task).is_some()
            && honeypot_view::board::synthesis::reading(task, Some(decision)).is_none()
    });
    let choices = choices.filter(|choice| reads || *choice != Choice::ReadResult);
    // The card of the report has the dark button until it is read.
    let report = card.and_then(|task| report_offer(task, Some(decision)));
    let reads_first = report.is_some_and(|report| report.first);
    for (ix, choice) in choices.enumerate() {
        let kind = if ix == 0 && !reads_first {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        };
        let target = decision.clone();
        row = row.child(
            with_tooltip(
                low(button(
                    SharedString::from(format!("review-{ix}-{}", decision.id)),
                    decisions::review_label(decision, choice),
                    kind,
                )),
                decisions::review_tip(decision, choice),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                decisions::run_choice(this, &target, choice, window, cx);
            })),
        );
    }
    still(shell, decision.id.as_str(), row)
}

/// In the conversation of an agent, no card is wider than what is said.
pub(super) fn in_talk(card: impl IntoElement) -> Div {
    div().w_full().max_w(px(column())).child(card)
}
