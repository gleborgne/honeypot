//! An answer on its way: said where it was given, never sent twice, and never lost when the
//! service refuses it. Every place that answers a request goes through [`start`] and [`finish`].

use gpui_kit::*;
use honeypot_core::{RequestId, TaskId};

use crate::app::Shell;
use crate::screens::code_changed::{self, Resend};
use crate::screens::decision_queue;
use crate::screens::review;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// The longest answer said again on its card.
const SAID_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Sending,
    /// The service took it; the request leaves the list with the next refresh.
    Taken,
    /// Refused, or no reply: the request still waits.
    Failed,
    /// Nobody waited for this answer any more.
    TooLate,
}

/// What the human answered to a request, and what became of it.
#[derive(Debug, Clone)]
pub struct Sent {
    words: SharedString,
    state: State,
    why: SharedString,
}

/// The service no longer knows the request: it was answered from another place.
fn is_gone(error: &ClientError) -> bool {
    match error {
        ClientError::NotFound(_) => true,
        ClientError::Api { code, .. } => {
            matches!(code.as_str(), "unknown_request" | "already_answered")
        }
        _ => false,
    }
}

/// An approval that would leave points open without a word about them.
pub fn opens_points(error: &ClientError) -> bool {
    matches!(error, ClientError::Api { code, .. } if code == "open_points")
}

/// `true` while an answer is on its way, or taken: no other can leave.
pub fn is_busy(shell: &Shell, id: &str) -> bool {
    let sent = shell.decisions.sent.get(id);
    sent.is_some_and(|sent| matches!(sent.state, State::Sending | State::Taken))
}

/// The answer `words` to the request `id` leaves. `false`: another one already did, or the
/// request came on screen under the pointer a moment ago.
pub fn start(shell: &mut Shell, id: &str, words: SharedString) -> bool {
    if is_busy(shell, id) || decision_queue::just_shown(shell) {
        return false;
    }
    let sent = Sent {
        words: one_line(&words),
        state: State::Sending,
        why: SharedString::default(),
    };
    shell.decisions.sent.insert(id.to_owned(), sent);
    decision_queue::sending(shell, id);
    true
}

fn one_line(words: &str) -> SharedString {
    let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= SAID_CHARS {
        return line.into();
    }
    let cut: String = line.chars().take(SAID_CHARS).collect();
    format!("{}…", cut.trim_end()).into()
}

/// What the service did with it. The draft goes only once the answer is taken.
pub fn finish(
    shell: &mut Shell,
    id: &str,
    error: Option<&ClientError>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (state, why) = match error {
        None => (State::Taken, SharedString::default()),
        Some(error) if is_gone(error) => (State::TooLate, SharedString::default()),
        // The connection was not there: the answer did not leave.
        Some(ClientError::Loading) => (State::Failed, tr("ui.sent.no_reply")),
        Some(error) => (State::Failed, error.to_string().into()),
    };
    if let Some(sent) = shell.decisions.sent.get_mut(id) {
        sent.state = state;
        sent.why = why;
    }
    if state == State::Taken {
        shell.decisions.replies.remove(id);
        shell.decisions.replying.remove(id);
    }
    match state {
        State::Taken => decision_queue::confirmed(shell, id, window, cx),
        State::TooLate => decision_queue::too_late(shell, id),
        _ => decision_queue::failed(shell, id),
    }
    cx.notify();
}

/// Sends an answer off the UI thread; the decision leaves the list when the service confirms.
/// `words`: how the card says it meanwhile.
pub(super) fn send(
    shell: &mut Shell,
    id: &RequestId,
    answer: Answer,
    words: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    send_request(shell, id, answer.into(), None, words, window, cx);
}

/// The same, with a comment, and with what was seen and written in a review: `draft` is its task,
/// whose words are forgotten once the answer is taken. `false`: nothing left.
pub fn send_request(
    shell: &mut Shell,
    id: &RequestId,
    request: AnswerRequest,
    draft: Option<TaskId>,
    words: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    if !start(shell, id.as_str(), words.clone()) {
        return false;
    }
    let (id, key) = (id.clone(), id.to_string());
    let sent = request.clone();
    shell.call_to(
        shell.machine_asking(&id),
        window,
        cx,
        move |client| Ok(client.answer(&id, sent)),
        move |shell, result, window, cx| {
            let error = result.err();
            finish(shell, &key, error.as_ref(), window, cx);
            let Some(error) = error else {
                if let Some(task) = &draft {
                    shell.review.forget(task, window, cx);
                }
                return;
            };
            let resend = Resend::Answer { request, draft };
            // What becomes of the open points is chosen in the review.
            if opens_points(&error) && review::choose(shell, &key, false, window, cx) {
                return;
            }
            // The queue says it on the spot.
            if !code_changed::ask(shell, &key, &error, resend, words, window, cx)
                && !decision_queue::shows(shell, &key)
            {
                shell.store.acted::<()>(Err(error));
            }
        },
    );
    cx.notify();
    true
}

/// Forgets what was sent about requests that are gone, except what the queue still says.
pub fn prune(shell: &mut Shell) {
    super::hiding::prune(shell);
    let gone: Vec<String> = shell
        .decisions
        .sent
        .iter()
        .filter(|(id, sent)| {
            sent.state != State::Sending
                && !shell.store.inbox.iter().any(|d| d.id.as_str() == *id)
                && !decision_queue::holds(shell, id)
        })
        .map(|(id, _)| id.clone())
        .collect();
    for id in gone {
        shell.decisions.sent.remove(&id);
    }
}

/// The words of an answer that came too late, for the queue to say it was not used.
pub fn unused(shell: &Shell, id: &str) -> Option<SharedString> {
    let sent = shell.decisions.sent.get(id)?;
    (sent.state == State::TooLate && !sent.words.is_empty()).then(|| sent.words.clone())
}

/// The line that takes the place of the buttons while an answer is on its way.
pub fn busy_line(shell: &Shell, id: &str) -> Option<Div> {
    let sent = shell.decisions.sent.get(id)?;
    let key = match sent.state {
        State::Sending => "ui.sent.sending",
        State::Taken => "ui.sent.taken",
        _ => return None,
    };
    let mark = match sent.state {
        State::Sending => spinner(format!("sending-{id}")).into_any_element(),
        _ => icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS).into_any_element(),
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .min_h(px(32.))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().flex_none().child(mark))
            .child(
                div()
                    .min_w_0()
                    .child(trf(key, &[("answer", sent.words.to_string())])),
            ),
    )
}

/// Why the last answer did not leave. Its words are still in their field.
pub fn failed_line(shell: &Shell, id: &str) -> Option<Div> {
    let sent = shell.decisions.sent.get(id)?;
    (sent.state == State::Failed).then(|| {
        div()
            .flex()
            .gap_1p5()
            .min_w_0()
            .text_color(c(theme::DANGER))
            .child(div().pt(px(2.)).flex_none().child(icon_colored(
                AppIcon::CircleAlert,
                ICON_SMALL,
                theme::DANGER,
            )))
            .child(div().flex_1().min_w_0().child(trf(
                "ui.sent.failed",
                &[
                    ("answer", sent.words.to_string()),
                    ("why", sent.why.to_string()),
                ],
            )))
    })
}

/// `--screen queue-sending`, `queue-failed`: an answer that never gets a reply, one refused.
pub fn demo(shell: &mut Shell, id: &str, refused: bool) {
    let why = ClientError::Unavailable("127.0.0.1:7420".into());
    let sent = Sent {
        words: tr("ui.inbox.permission.once"),
        state: if refused {
            State::Failed
        } else {
            State::Sending
        },
        why: why.to_string().into(),
    };
    shell.decisions.sent.insert(id.to_owned(), sent);
    if !refused {
        decision_queue::sending(shell, id);
    }
}

#[cfg(test)]
mod tests {
    use super::{SAID_CHARS, is_gone, one_line};
    use honeypot_client::ClientError;

    #[test]
    fn a_request_answered_elsewhere_is_told_from_a_refusal() {
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: String::new(),
        };
        assert!(is_gone(&api("unknown_request")));
        assert!(is_gone(&api("already_answered")));
        assert!(is_gone(&ClientError::NotFound("r1".into())));
        assert!(!is_gone(&api("not_running")));
        assert!(!is_gone(&ClientError::Unavailable("down".into())));
    }

    #[test]
    fn a_long_answer_is_said_in_one_short_line() {
        assert_eq!(one_line("a\n b").as_ref(), "a b");
        let long = one_line(&"mot ".repeat(100));
        assert!(long.chars().count() <= SAID_CHARS + 1 && long.ends_with('…'));
    }
}
