//! What is common to the turns of an agent of an execution and to those of a chat: what is
//! sent, what has no answer yet, what the context holds.

use honeypot_config::model::Effort;
use honeypot_core::{
    Attachment, ContextUse, HarnessKind, SessionControls, SessionSettings, SettingsChange,
};
use honeypot_harness::{LiveSettings, UserMessage};

use crate::error::EngineError;
use crate::handover::CUT;
use crate::mailbox::InboxMessage;
use crate::messages::for_agent;

/// One message to a harness session: a text of HoneyPot, then what the human wrote.
#[derive(Debug, Clone, Default)]
pub(crate) struct Outgoing {
    pub text: Option<UserMessage>,
    /// The attachments the images of `text` come from.
    pub attachments: Vec<Attachment>,
    pub humans: Vec<InboxMessage>,
}

impl Outgoing {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: Some(UserMessage::text(text)),
            ..Self::default()
        }
    }

    pub fn humans(humans: Vec<InboxMessage>) -> Self {
        Self {
            humans,
            ..Self::default()
        }
    }

    /// Adds what the human wrote.
    pub fn with(mut self, humans: Vec<InboxMessage>) -> Self {
        self.humans.extend(humans);
        self
    }

    /// `before` is told first.
    pub fn after(mut self, before: Option<Self>) -> Self {
        if let Some(before) = before {
            let text = before.message();
            let text = UserMessage::merge([text].into_iter().chain(self.text.take()));
            self.text = Some(text);
            self.attachments.splice(0..0, before.all_attachments());
        }
        self
    }

    /// The same, with the words of the human in the text: they are not told apart any more.
    pub fn flat(self) -> Self {
        Self {
            text: Some(self.message()),
            attachments: self.all_attachments(),
            humans: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.humans.is_empty()
    }

    /// As the agent reads it.
    pub fn message(&self) -> UserMessage {
        let humans = self.humans.iter().map(|m| UserMessage {
            text: for_agent(&m.by, m.message.text.clone()),
            images: m.message.images.clone(),
        });
        UserMessage::merge(self.text.clone().into_iter().chain(humans))
    }

    pub fn all_attachments(&self) -> Vec<Attachment> {
        let humans = self.humans.iter().flat_map(|m| &m.attachments);
        self.attachments.iter().chain(humans).cloned().collect()
    }
}

/// What an agent was sent since its last completed turn, in order.
#[derive(Debug, Default)]
pub(crate) struct Asked(Vec<Outgoing>);

impl Asked {
    pub fn push(&mut self, sent: Outgoing) {
        self.0.push(sent);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Everything, as one message to send again. `None`: nothing.
    pub fn take_all(&mut self) -> Option<Outgoing> {
        let all = std::mem::take(&mut self.0);
        if all.is_empty() {
            return None;
        }
        Some(Outgoing {
            text: Some(UserMessage::merge(all.iter().map(Outgoing::message))),
            attachments: all.iter().flat_map(Outgoing::all_attachments).collect(),
            humans: Vec::new(),
        })
    }

    /// The human messages, which stay in the list.
    pub fn humans(&self) -> Vec<InboxMessage> {
        self.0.iter().flat_map(|sent| sent.humans.clone()).collect()
    }

    /// Nothing is left of the account: what to go on with under another one. `heard`: the
    /// agent worked in this turn, and knows all but the last `unread` ones.
    pub fn take_cut(&mut self, heard: bool, unread: usize) -> Outgoing {
        if !heard {
            return self.take_all().unwrap_or_default();
        }
        let (humans, rest) = self.take_unread(unread);
        Outgoing::humans(humans)
            .after(rest)
            .after(Some(Outgoing::text(CUT)))
            .flat()
    }

    /// The turn was stopped before the agent read the last `unread` ones. Returns the human
    /// messages among them, and the rest, to say before the next message.
    pub fn take_unread(&mut self, unread: usize) -> (Vec<InboxMessage>, Option<Outgoing>) {
        let all = std::mem::take(&mut self.0);
        let read = all.len().saturating_sub(unread);
        let mut humans = Vec::new();
        let mut rest: Option<Outgoing> = None;
        for mut sent in all.into_iter().skip(read) {
            humans.append(&mut sent.humans);
            if !sent.is_empty() {
                rest = Some(sent.after(rest));
            }
        }
        (humans, rest)
    }

    /// The human messages, when the session never took anything.
    pub fn take_humans(&mut self) -> Vec<InboxMessage> {
        self.0.drain(..).flat_map(|sent| sent.humans).collect()
    }
}

/// Can `model` be given to a harness? It goes on its command line.
pub fn is_model_name(model: &str) -> bool {
    !model.is_empty()
        && !model.starts_with('-')
        && !model.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Whether a session whose harness has these `controls` can take `change`.
pub(crate) fn check_change(
    change: &SettingsChange,
    controls: SessionControls,
) -> Result<(), EngineError> {
    for (asked, can, what) in [
        (
            change.mode.is_some(),
            controls.access_mode,
            "change its access mode",
        ),
        (change.model.is_some(), controls.model, "change its model"),
        (
            change.effort.is_some(),
            controls.effort,
            "change its effort",
        ),
    ] {
        if asked && !can {
            return Err(EngineError::NotSupported(what));
        }
    }
    if let Some(model) = &change.model
        && !is_model_name(model)
    {
        return Err(EngineError::InvalidSetting(model.clone()));
    }
    if let Some(effort) = &change.effort
        && serde_json::from_value::<Effort>(effort.as_str().into()).is_err()
    {
        return Err(EngineError::InvalidSetting(effort.clone()));
    }
    Ok(())
}

/// The model and effort of a session: what the human chose, or those of its definition.
pub(crate) fn wanted(settings: &SessionSettings, defaults: &LiveSettings) -> LiveSettings {
    LiveSettings {
        model: settings.model.clone().or_else(|| defaults.model.clone()),
        effort: settings.effort.clone().or_else(|| defaults.effort.clone()),
    }
}

/// What has to change to go from `applied` to `wanted`. `None`: nothing.
pub(crate) fn difference(applied: &LiveSettings, wanted: &LiveSettings) -> Option<LiveSettings> {
    let changed = |from: &Option<String>, to: &Option<String>| to.clone().filter(|_| from != to);
    let out = LiveSettings {
        model: changed(&applied.model, &wanted.model),
        effort: changed(&applied.effort, &wanted.effort),
    };
    (out != LiveSettings::default()).then_some(out)
}

/// A move of the context worth a line in the journal, when the window is not known.
const STEP_TOKENS: u64 = 2_000;

/// What the context of an agent holds, and what the journal says of it.
#[derive(Debug, Clone, Default)]
pub(crate) struct ContextMeter {
    now: ContextUse,
    journaled: Option<ContextUse>,
    session: Option<(HarnessKind, Option<String>)>,
}

impl ContextMeter {
    pub fn new(now: ContextUse) -> Self {
        Self {
            now,
            ..Self::default()
        }
    }

    pub fn now(&self) -> ContextUse {
        self.now
    }

    /// A session starts: another model counts from nothing.
    pub fn start(&mut self, harness: HarnessKind, model: Option<String>) {
        let session = Some((harness, model));
        if self.session.is_some() && self.session != session {
            self.now = ContextUse::default();
        }
        self.session = session;
        self.journaled = None;
    }

    /// The running session goes on with another model: its window is not known yet.
    pub fn change_model(&mut self, model: Option<String>) -> Option<ContextUse> {
        if let Some((_, current)) = &mut self.session {
            *current = model;
        }
        self.now.window = None;
        self.flush()
    }

    /// Takes a report of the harness. Returns what to journal, when it moved enough.
    pub fn report(&mut self, newer: ContextUse) -> Option<ContextUse> {
        self.now = self.now.updated(newer);
        let Some(before) = self.journaled else {
            return self.flush();
        };
        let step = self.now.window.map_or(STEP_TOKENS, |w| (w / 100).max(1));
        let moved = match (before.tokens, self.now.tokens) {
            (Some(a), Some(b)) => a.abs_diff(b) >= step,
            (a, b) => a != b,
        };
        (moved || before.window != self.now.window)
            .then(|| self.flush())
            .flatten()
    }

    /// The harness summed up the conversation: its size is the one it says, if it does.
    pub fn compacted(&mut self, tokens_after: Option<u64>) {
        self.now.tokens = tokens_after;
        self.journaled = Some(self.now);
    }

    /// What the journal does not say yet.
    pub fn flush(&mut self) -> Option<ContextUse> {
        let news = self.now != self.journaled.unwrap_or_default();
        self.journaled = Some(self.now);
        news.then_some(self.now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::{Actor, MessageDelivery};

    fn human(text: &str) -> InboxMessage {
        InboxMessage {
            id: text.to_owned(),
            message: UserMessage::text(text),
            attachments: Vec::new(),
            by: Actor::Human,
            delivery: MessageDelivery::Immediate,
            hold: false,
            tracked: false,
        }
    }

    #[test]
    fn unread_messages_come_back_and_the_prompt_is_kept() {
        let mut asked = Asked::default();
        asked.push(Outgoing::text("prompt"));
        asked.push(Outgoing::humans(vec![human("a")]));
        asked.push(Outgoing::humans(vec![human("b")]));
        let (humans, rest) = asked.take_unread(1);
        assert_eq!(humans.len(), 1);
        assert_eq!(humans[0].id, "b");
        assert!(rest.is_none());

        asked.push(Outgoing::text("prompt"));
        asked.push(Outgoing::humans(vec![human("a")]));
        let (humans, rest) = asked.take_unread(5);
        assert_eq!(humans.len(), 1);
        let next = Outgoing::humans(vec![human("c")]).after(rest);
        assert_eq!(next.message().text, "prompt\n\nc");
        assert!(asked.take_all().is_none());
    }

    #[test]
    fn everything_without_an_answer_is_one_message() {
        let mut asked = Asked::default();
        asked.push(Outgoing::text("prompt").with(vec![human("a")]));
        asked.push(Outgoing::humans(vec![human("b")]));
        let all = asked.take_all().map(|m| m.message().text);
        assert_eq!(all.as_deref(), Some("prompt\n\na\n\nb"));
    }

    #[test]
    fn only_the_settings_that_differ_change() {
        let of = |model: Option<&str>, effort: Option<&str>| LiveSettings {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
        };
        let now = of(Some("opus"), None);
        assert_eq!(difference(&now, &now), None);
        assert_eq!(
            difference(&now, &of(Some("opus"), Some("high"))),
            Some(of(None, Some("high")))
        );
    }

    #[test]
    fn the_context_is_journaled_when_it_moves() {
        let tokens = |tokens| ContextUse {
            tokens: Some(tokens),
            window: None,
        };
        let mut meter = ContextMeter::default();
        meter.start(HarnessKind::Fake, Some("a".into()));
        assert_eq!(meter.report(ContextUse::default()), None, "nothing known");
        assert_eq!(meter.report(tokens(5_000)), Some(tokens(5_000)));
        assert_eq!(meter.report(tokens(5_500)), None);
        assert_eq!(meter.flush(), Some(tokens(5_500)));
        assert_eq!(meter.flush(), None);
        meter.compacted(None);
        assert_eq!(meter.now().tokens, None);
        meter.report(tokens(900));
        meter.start(HarnessKind::Fake, Some("b".into()));
        assert_eq!(meter.now(), ContextUse::default());
    }
}
