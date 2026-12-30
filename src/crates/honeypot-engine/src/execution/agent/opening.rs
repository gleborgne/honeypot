//! What a session starts with: its first message, and what an agent does after a restart.

use honeypot_core::HumanAnswer;

use crate::mailbox::Mailbox;
use crate::mcp::answer_text;
use crate::turns::Outgoing;

use crate::execution::restart::{Asked, Restart};

use super::AgentRun;

/// The first message of a session.
#[derive(Clone)]
pub(super) struct Opening {
    /// Session to go on with. `None`: a new one.
    pub(super) resume: Option<String>,
    pub(super) outgoing: Outgoing,
    /// Last message of the agent in its previous sessions.
    pub(super) last_message: Option<String>,
}

/// What an agent does next.
pub(super) enum Next {
    Open(Opening),
    /// It sleeps without a process until its agents have finished.
    Doze {
        session: String,
        /// To tell it when it wakes up.
        note: Option<String>,
        last_message: Option<String>,
    },
    /// It asked the human something before the service stopped: it waits without a process for
    /// the answers.
    Asked {
        session: String,
        note: String,
        questions: Vec<Asked>,
    },
    /// The human stopped it: it waits without a process for their next message.
    Wait {
        session: Option<String>,
        /// To tell it before that message.
        carry: Option<Outgoing>,
        last_message: Option<String>,
    },
}

const RESTARTED: &str = "The HoneyPot service stopped and has just restarted.";

/// What an agent reads first after a restart of the service.
pub(super) fn after_restart(run: &AgentRun, restart: Restart, inbox: &Mailbox) -> Next {
    let prompt = run.prompt.trim_end();
    // What waits for a stopped agent keeps waiting; what a signed-out one left goes first.
    let hold = restart.waiting || restart.unanswered.is_some();
    if hold {
        inbox.hold(&restart.messages);
    }
    let Some(session) = restart.session else {
        let why = restart.again.as_deref().unwrap_or(
            "You had started this work when the HoneyPot service restarted, and your \
             conversation is lost.",
        );
        let note = format!(
            "## After a restart\n\n{why} Look first at what is already done: files, documents, \
             artifacts.\n{}",
            restart.facts
        );
        let work = match restart.unanswered {
            Some(left) if left.message().text.contains(prompt) => left,
            left => left.unwrap_or_default().after(Some(Outgoing::text(prompt))),
        };
        let outgoing = Outgoing::text(note).after(Some(work));
        if restart.waiting {
            return Next::Wait {
                session: None,
                carry: Some(outgoing),
                last_message: None,
            };
        }
        return Next::Open(Opening {
            resume: None,
            outgoing: outgoing.with(inbox.take_call()),
            last_message: None,
        });
    };
    if restart.waiting {
        return Next::Wait {
            session: Some(session),
            carry: (!restart.heard).then(|| Outgoing::text(prompt)),
            last_message: None,
        };
    }
    if restart.asleep {
        return Next::Doze {
            session,
            note: Some(
                "The HoneyPot service restarted while you were waiting. Claim again the files \
                 you were working on, if any."
                    .to_owned(),
            ),
            last_message: None,
        };
    }
    if let Some(why) = restart.again {
        let note = format!("{why}\n{}", restart.facts);
        return Next::Open(Opening {
            resume: Some(session),
            outgoing: Outgoing::text(note.trim_end()).with(inbox.take_call()),
            last_message: None,
        });
    }
    if !restart.questions.is_empty() {
        return Next::Asked {
            session,
            note: format!(
                "{RESTARTED} Your conversation goes on where it stopped, and the files are as \
                 they were. Claim again the files you were working on, if any.\n{}",
                restart.facts
            ),
            questions: restart.questions,
        };
    }
    let note = format!(
        "{RESTARTED} Your conversation goes on where \
         it stopped, and the files are as they were. What you were doing may be half done: \
         check before you do it again. A question you had asked was withdrawn: ask it again if \
         you still need the answer. Claim again the files you were working on, if any.\n{}",
        restart.facts
    );
    let outgoing = match restart.unanswered {
        // It was cut again before it could be told.
        Some(left) if left.message().text.contains(RESTARTED) => left,
        Some(left) => left.after(Some(Outgoing::text(note))),
        None => Outgoing::text(note),
    };
    Next::Open(Opening {
        resume: Some(session),
        outgoing: outgoing.with(inbox.take_call()),
        last_message: None,
    })
}

/// The prompt that resumes a parked session.
pub(super) fn resume_prompt(answers: &[(String, HumanAnswer)]) -> String {
    let mut out = String::from(
        "While you waited for the user, your session was paused. The user has now \
         answered; continue your work with these answers.\n",
    );
    for (question, answer) in answers {
        out.push_str(&format!(
            "\nQuestion: {question}\nAnswer: {}\n",
            answer_text(answer)
        ));
    }
    out
}
