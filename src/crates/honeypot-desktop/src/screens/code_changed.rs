//! "The code changed while it waited": the service held an answer back, because files were changed
//! by hand since the review or the question came, or since the human looked at it. The dialog
//! lists them, then sends the answer again, or opens the review. Used by every place that answers.

use gpui_kit::*;
use honeypot_core::{ExecutionId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::decisions::sending;
use crate::screens::review::hand_edits;
use crate::screens::{close_task, points, review};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::hand_edits::{asks_corrections, concerned, needs_a_look, with_seen};

/// What goes once the human saw the changes.
#[derive(Debug, Clone)]
pub enum Resend {
    /// `draft`: the review whose message and comments go with it.
    Answer {
        request: AnswerRequest,
        draft: Option<TaskId>,
    },
    /// "Approve and close", from its dialog, which stays under this one.
    CloseTask,
    /// Corrections with the points of the task, from their dialog, under this one too.
    Points,
}

impl Resend {
    fn asks_corrections(&self) -> bool {
        match self {
            Self::Answer { request, .. } => asks_corrections(&request.answer),
            Self::CloseTask => false,
            Self::Points => true,
        }
    }
}

pub struct CodeChanged {
    decision: Decision,
    resend: Resend,
    words: SharedString,
    /// The changes, read again; `None` meanwhile.
    code: Option<ReviewCode>,
    error: Option<SharedString>,
}

/// Opens the dialog when the service refused an answer because of the code. `false` for any other
/// error, which the caller says itself.
pub fn ask(
    shell: &mut Shell,
    id: &str,
    error: &ClientError,
    resend: Resend,
    words: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    if !needs_a_look(error) {
        return false;
    }
    let decision = shell.store.inbox.iter().find(|d| d.id.as_str() == id);
    let Some(decision) = decision.cloned() else {
        return false;
    };
    let execution = decision.execution.clone();
    shell.code_changed = Some(CodeChanged {
        decision,
        resend,
        words,
        code: None,
        error: None,
    });
    read(shell, execution, window, cx);
    true
}

fn read(shell: &mut Shell, run: ExecutionId, window: &mut Window, cx: &mut Context<Shell>) {
    let asked = run.clone();
    let from = shell.code_changed.as_ref();
    let at = from.and_then(|dialog| shell.machine_asking(&dialog.decision.id));
    shell.call_to(
        at,
        window,
        cx,
        move |client| Ok(client.review_code(&asked)),
        move |shell, result, _, cx| {
            let dialog = shell.code_changed.as_mut();
            let Some(dialog) = dialog.filter(|d| d.decision.execution == run) else {
                return;
            };
            match result {
                Ok(code) => dialog.code = Some(code),
                Err(error) => dialog.error = Some(error.to_string().into()),
            }
            cx.notify();
        },
    );
}

/// Sends the answer again, with the code the human just saw.
fn go(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(CodeChanged {
        code: Some(code), ..
    }) = &shell.code_changed
    else {
        return;
    };
    let seen = code.revision.clone();
    let Some(dialog) = shell.code_changed.take() else {
        return;
    };
    match dialog.resend {
        Resend::Answer { request, draft } => {
            let (id, request) = (dialog.decision.id, with_seen(request, seen));
            let sent = sending::send_request(shell, &id, request, draft, dialog.words, window, cx);
            let task = dialog.decision.task;
            if sent && shell.route == Route::Review(task.clone()) {
                review::back_to_work(shell, &task, window, cx);
            }
        }
        Resend::CloseTask => close_task::close_seen(shell, seen, window, cx),
        Resend::Points => points::submit_seen(shell, seen, window, cx),
    }
    cx.notify();
}

/// Opens the review instead: what is written there is still there.
fn see(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.code_changed.take() else {
        return;
    };
    match dialog.resend {
        Resend::CloseTask => shell.close_task = None,
        Resend::Points => _ = shell.points.close(),
        Resend::Answer { .. } => {}
    }
    shell.go(Route::Review(dialog.decision.task), window, cx);
}

/// `--screen dialog-hand-edits`: the review approved without having been seen.
pub fn demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let review = |d: &&Decision| matches!(d.body, DecisionBody::DiffReview { .. });
    if let Some(id) = shell.store.inbox.iter().find(review).map(|d| d.id.clone()) {
        let words = tr("ui.review.quick.approve");
        sending::send_request(shell, &id, Answer::Approve.into(), None, words, window, cx);
    }
}

pub fn render(shell: &Shell, window: &Window, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.code_changed.as_ref()?;
    let decision = &dialog.decision;
    let is_review = matches!(decision.body, DecisionBody::DiffReview { .. });
    let mut panel = modal_panel(600.).child(dialog_title(
        trf(
            "ui.review.edits_dialog.title",
            &[("task", decision.task_title.clone())],
        ),
        dialog_close("code-changed-x", true).on_click(cx.listener(|this, _, _, cx| {
            this.code_changed = None;
            cx.notify();
        })),
    ));
    if !dialog.words.is_empty() {
        panel = panel.child(div().line_clamp(3).child(trf(
            "ui.review.edits_dialog.not_sent",
            &[("answer", dialog.words.to_string())],
        )));
    }
    let corrections = dialog.resend.asks_corrections();
    panel = match (&dialog.code, &dialog.error) {
        (Some(code), _) if concerned(code, corrections).is_empty() => {
            panel.child(div().child(tr("ui.review.edits_dialog.nothing")))
        }
        (Some(code), _) => panel.child(
            hand_edits::frame()
                .child(hand_edits::title(concerned(code, corrections)))
                .child(hand_edits::list(concerned(code, corrections), window))
                .child(hand_edits::sentences(code, corrections)),
        ),
        (None, Some(error)) => panel.child(div().text_color(c(theme::DANGER)).child(error.clone())),
        (None, None) => panel.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(spinner("code-changed-reading"))
                .child(tr("ui.review.edits_dialog.reading")),
        ),
    };
    let send = button_with_icon(
        "code-changed-go",
        AppIcon::Send,
        tr("ui.review.edits_dialog.go"),
        BtnKind::Primary,
    );
    let send = if dialog.code.is_some() {
        send.on_click(cx.listener(|this, _, window, cx| go(this, window, cx)))
    } else {
        disabled(send)
    };
    let look = is_review.then(|| {
        button(
            "code-changed-see",
            tr("ui.review.edits_dialog.see"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(|this, _, window, cx| see(this, window, cx)))
    });
    let cancel = button(
        "code-changed-cancel",
        tr("ui.review.edits_dialog.cancel"),
        BtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.code_changed = None;
        cx.notify();
    }));
    let actions = div()
        .flex()
        .flex_wrap()
        .justify_end()
        .gap_2()
        .child(cancel)
        .children(look)
        .child(send);
    Some(modal("code-changed", panel.child(actions)))
}
