//! A message from the click to the conversation: it is drawn there at once, and its field is free
//! again. What becomes of it is worked out by [`honeypot_view::outbox`]; here are the calls, the
//! fields and the drawing.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::*;
use honeypot_client::{ClientResult, ConversationRef, OutgoingMessage, ServiceClient};
use honeypot_core::MachineId;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::outbox::{self, Leaving, Outbox, Place, words_back};
use honeypot_view::tabs::Tab;

use super::{Composer, SENT, WriteTo, pictures};
use crate::app::Shell;
use crate::screens::{chats, cockpit, project_sheet};

/// What the screen keeps with a message on its way: its box, and its pictures ready to draw.
pub struct Kept {
    to: WriteTo,
    previews: Vec<Arc<Image>>,
}

pub type Messages = Outbox<Kept>;

impl WriteTo {
    /// The conversation it writes in now.
    fn place(&self, shell: &Shell) -> Option<Place> {
        match self {
            Self::Task(task, tab) if !matches!(tab, Tab::Agent(_)) => {
                Some(Place::Task(task.clone()))
            }
            Self::Project => project_sheet::shown(shell).map(Place::Project),
            _ => self.reader(shell).map(Place::Talk),
        }
    }
}

impl Composer {
    /// What was written leaves the field, the keyboard stays in it.
    fn empty(&mut self, window: &mut Window, cx: &mut Context<Shell>) -> Vec<Arc<Image>> {
        self.commands.close();
        self.images.clear();
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        std::mem::take(&mut self.previews)
    }

    fn take_back(
        &mut self,
        message: OutgoingMessage,
        previews: Vec<Arc<Image>>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let field = self.input.read(cx);
        let now = field.value();
        let after = now.len().saturating_sub(field.cursor());
        let words = words_back(&message.text, &now);
        // The human may be typing: what follows goes where they were.
        let caret = words.len().saturating_sub(after);
        self.images.splice(0..0, message.images);
        self.previews.splice(0..0, previews);
        self.input.update(cx, |input, cx| {
            input.set_value(words, window, cx);
            input.set_selected_range(caret..caret, cx);
        });
    }
}

/// Sends what a box holds: `message` was read from it.
pub fn post<T: Send + 'static>(
    shell: &mut Shell,
    to: WriteTo,
    machine: Option<MachineId>,
    message: OutgoingMessage,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, OutgoingMessage) -> ClientResult<T> + Send + 'static,
) {
    let Some(place) = to.place(shell) else {
        return;
    };
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let previews = composer.empty(window, cx);
    let (message, turn) = shell.outbox.leave(place, message, Kept { to, previews });
    let id = message.id.clone().unwrap_or_default();
    let refused = id.clone();
    cx.notify();
    shell.call_or(
        machine,
        window,
        cx,
        move |client| {
            turn.wait();
            let answer = job(client, message);
            drop(turn);
            answer
        },
        move |shell, _, _, _| shell.outbox.taken(&id),
        move |shell, window, cx| {
            settle(shell);
            if shell.outbox.refused(&refused) {
                give_back(shell, window, cx);
            } else {
                // Only the answer was lost: the message is there.
                shell.store.error = None;
            }
        },
    );
}

/// After a reading of the screen: the messages that arrived leave, the refused ones whose field is
/// back give it their words.
pub fn follow(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if !shell.outbox.is_empty() {
        settle(shell);
        give_back(shell, window, cx);
    }
}

fn settle(shell: &mut Shell) {
    let now = Instant::now();
    for place in shell.outbox.places() {
        let known = known(shell, &place);
        shell.outbox.settle(&place, &known, now);
    }
}

fn give_back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let mut outbox = std::mem::take(&mut shell.outbox);
    let back = outbox.give_back(|leaving| {
        let to = &leaving.with.to;
        to.place(shell).as_ref() == Some(&leaving.place) && to.has_field(shell)
    });
    shell.outbox = outbox;
    // The first one written ends on top.
    for Leaving { message, with, .. } in back.into_iter().rev() {
        if let Some(composer) = with.to.composer(shell) {
            composer.take_back(message, with.previews, window, cx);
        }
    }
}

/// The ids this conversation holds, as the screen knows it.
fn known(shell: &Shell, place: &Place) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut add = |id: &str| {
        ids.insert(id.to_owned());
    };
    match place {
        Place::Task(task) if shell.thread.task.as_ref() == Some(task) => {
            outbox::written(shell.thread.said()).for_each(add);
        }
        Place::Task(_) => {}
        Place::Talk(ConversationRef::Chat(chat)) => {
            if let Some(detail) = chats::detail(shell).filter(|d| d.summary.id == *chat) {
                outbox::said(&detail.entries).for_each(add);
            }
        }
        Place::Talk(ConversationRef::Agent(agent)) => {
            for read in [
                shell.thread.transcript(agent),
                cockpit::transcript(shell, agent),
            ] {
                let entries = read.map_or(&[][..], |transcript| &transcript.entries);
                outbox::said(entries).for_each(&mut add);
            }
        }
        Place::Project(project) => {
            if project_sheet::shown(shell).as_ref() == Some(project) {
                outbox::said(project_sheet::entries(shell)).for_each(add);
            }
        }
    }
    ids
}

/// A message to draw after the conversation.
pub struct Going {
    pub id: String,
    pub text: String,
    previews: Vec<Arc<Image>>,
}

/// The messages `to` sent that its conversation does not show yet, oldest first.
pub fn going(shell: &Shell, to: &WriteTo) -> Vec<Going> {
    if shell.outbox.is_empty() {
        return Vec::new();
    }
    let Some(place) = to.place(shell) else {
        return Vec::new();
    };
    let known = known(shell, &place);
    let at = shell.outbox.at(&place, &known).into_iter();
    at.map(|leaving| Going {
        id: leaving.id().to_owned(),
        text: leaving.words(),
        previews: leaving.with.previews.clone(),
    })
    .collect()
}

impl Going {
    /// On one line.
    pub fn title(&self) -> SharedString {
        match self.text.lines().next() {
            Some(line) => line.to_owned().into(),
            None => trn("ui.talk.turn.pictures", self.previews.len()),
        }
    }

    /// Its pictures, as large as they will be.
    pub fn images(&self, cx: &mut Context<Shell>) -> Option<Div> {
        let images = self.previews.iter().enumerate().map(|(n, image)| {
            let id = SharedString::from(format!("going-{}-{n}", self.id));
            pictures::thumbnail(id, Arc::clone(image), SENT, cx)
        });
        let images: Vec<_> = images.collect();
        (!images.is_empty()).then(|| div().flex().flex_wrap().gap_2().children(images))
    }

    /// Its bubble in a conversation drawn by [`super::column`]. The state is beside it: the
    /// bubble keeps its height when the real one comes.
    pub(super) fn bubble(&self, cx: &mut Context<Shell>) -> Div {
        let state = div()
            .flex_none()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(tr("ui.thread.sending"));
        let mut bubble = super::my_bubble();
        if !self.text.is_empty() {
            bubble = bubble.child(self.text.clone());
        }
        div()
            .flex()
            .justify_end()
            .items_end()
            .gap_2()
            .child(state)
            .child(bubble.children(self.images(cx)))
    }
}

/// The bubbles of [`going`], under the others.
pub fn going_bubbles(shell: &Shell, to: &WriteTo, cx: &mut Context<Shell>) -> Vec<Div> {
    let going = going(shell, to);
    going.iter().map(|message| message.bubble(cx)).collect()
}

/// A message on its way that nothing sends, for a demo screen.
pub fn show_going(shell: &mut Shell, to: WriteTo, text: &str) {
    if let Some(place) = to.place(shell) {
        let message = OutgoingMessage {
            text: text.to_owned(),
            ..OutgoingMessage::default()
        };
        let previews = Vec::new();
        shell.outbox.leave(place, message, Kept { to, previews });
    }
}
