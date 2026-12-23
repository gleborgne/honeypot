//! What the creation of a task did, said on top of the screen the human stayed on (the bottom is
//! where they write), with a button that goes to the task.

use std::time::Duration;

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};

/// How long the card stays when all went well.
const SAID_FOR: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct Said {
    card: Option<Card>,
    /// Counts the cards, so that an old timer does not close a newer one.
    count: usize,
}

struct Card {
    task: TaskId,
    text: SharedString,
}

/// What came of a creation, beyond the task itself.
#[derive(Clone, Copy)]
pub(super) struct Done {
    /// Files did not go through.
    pub(super) files_missing: bool,
    /// The human asked for the launch.
    pub(super) wanted: bool,
    pub(super) launched: bool,
}

impl Done {
    fn key(self) -> &'static str {
        match (self.files_missing, self.wanted, self.launched) {
            (true, true, _) => "ui.new.said.files_not_launched",
            (true, false, _) => "ui.new.said.files",
            (false, true, false) => "ui.new.said.not_launched",
            (false, true, true) => "ui.new.said.launched",
            (false, false, _) => "ui.new.said.created",
        }
    }

    /// Nothing is left to do: the card may go away by itself.
    fn is_well(self) -> bool {
        !self.files_missing && self.wanted == self.launched
    }
}

pub(super) fn say(
    shell: &mut Shell,
    task: TaskId,
    title: String,
    done: Done,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let said = &mut shell.new_task.said;
    let text = trf(done.key(), &[("name", title)]);
    said.card = Some(Card { task, text });
    said.count += 1;
    let count = said.count;
    if done.is_well() {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAID_FOR).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.new_task.said.count == count {
                    shell.new_task.said.card = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    cx.notify();
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let card = shell.new_task.said.card.as_ref()?;
    let task = card.task.clone();
    let label = tr("ui.new.said.open");
    let open = with_tooltip(said_action("new-task-open", label.clone()), label)
        .child(icon(AppIcon::OpenTask, ICON))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.new_task.said.card = None;
            this.open_task(&task, window, cx);
        }));
    let close = said_action("new-task-said-close", tr("ui.icons.close"))
        .child(icon(AppIcon::Close, ICON_SMALL))
        .on_click(cx.listener(|this, _, _, cx| {
            this.new_task.said.card = None;
            cx.notify();
        }));
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(12.))
            .flex()
            .justify_center()
            .child(said_card("new-task-said", card.text.clone(), [open, close])),
    )
}

#[cfg(test)]
mod tests {
    use super::Done;

    #[test]
    fn only_what_went_well_goes_away_by_itself() {
        let said = |files_missing, wanted, launched| {
            let done = Done {
                files_missing,
                wanted,
                launched,
            };
            (done.key(), done.is_well())
        };
        assert_eq!(said(false, false, false), ("ui.new.said.created", true));
        assert_eq!(said(false, true, true), ("ui.new.said.launched", true));
        assert_eq!(
            said(false, true, false),
            ("ui.new.said.not_launched", false)
        );
        assert_eq!(said(true, false, false), ("ui.new.said.files", false));
        assert_eq!(
            said(true, true, false),
            ("ui.new.said.files_not_launched", false)
        );
    }
}
