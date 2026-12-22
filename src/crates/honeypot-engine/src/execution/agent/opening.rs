//! What a session starts with: its first message, and the human messages waiting for it.

use honeypot_core::HumanAnswer;
use honeypot_harness::UserMessage;
use tokio::sync::mpsc;

use crate::mcp::answer_text;
use crate::messages::InboxMessage;

use crate::execution::restart::Restart;

use super::AgentRun;

/// The human messages of an agent, whether a session runs or not.
pub(super) struct Inbox {
    pub(super) rx: mpsc::UnboundedReceiver<InboxMessage>,
    /// Waiting for the next turn.
    pub(super) held: Vec<InboxMessage>,
}

impl Inbox {
    pub(super) fn pull(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            self.held.push(message);
        }
    }

    /// `text` and what is held, as one message, with the ids of the human messages in it.
    pub(super) fn take_with(&mut self, text: Option<String>) -> (UserMessage, Vec<String>) {
        let ids = self.held.iter().map(|m| m.id.clone()).collect();
        let messages = self.held.drain(..).map(|m| m.message);
        let merged = UserMessage::merge(text.map(UserMessage::text).into_iter().chain(messages));
        (merged, ids)
    }
}

/// The first message of a session.
pub(super) struct Opening {
    /// Session to go on with. `None`: a new one.
    pub(super) resume: Option<String>,
    pub(super) message: UserMessage,
    /// The human messages in it.
    pub(super) delivers: Vec<String>,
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
}

/// What an agent reads first after a restart of the service.
pub(super) fn after_restart(run: &AgentRun, restart: Restart, inbox: &mut Inbox) -> Next {
    inbox.held = restart.messages;
    let Some(session) = restart.session else {
        let note = format!(
            "{}\n\n## After a restart\n\nYou had started this work when the HoneyPot service \
             restarted, and your conversation is lost. Look first at what is already done: \
             files, documents, artifacts.\n{}",
            run.prompt.trim_end(),
            restart.facts
        );
        let (message, delivers) = inbox.take_with(Some(note));
        return Next::Open(Opening {
            resume: None,
            message,
            delivers,
            last_message: None,
        });
    };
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
    let note = format!(
        "The HoneyPot service stopped and has just restarted. Your conversation goes on where \
         it stopped, and the files are as they were. What you were doing may be half done: \
         check before you do it again. A question you had asked was withdrawn: ask it again if \
         you still need the answer. Claim again the files you were working on, if any.\n{}",
        restart.facts
    );
    let (message, delivers) = inbox.take_with(Some(note));
    Next::Open(Opening {
        resume: Some(session),
        message,
        delivers,
        last_message: None,
    })
}

/// The prompt that resumes a parked session.
pub(super) fn resume_prompt(answers: &[(String, HumanAnswer)]) -> String {
    let mut out = String::from(
        "While you waited for the human, your session was paused. The human has now \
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
