//! What the creation of a task did, said on top of the screen the human stayed on (the bottom is
//! where they write), with a button that goes to the task.

use std::time::Duration;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::launching::{self, Retry};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::motion::{MENU, appear};

/// How long the card stays when all went well.
const SAID_FOR: Duration = Duration::from_secs(10);

/// One card for each task, the newest at the bottom: a launch that failed is not hidden by the
/// next task.
#[derive(Default)]
pub(super) struct Said {
    cards: Vec<Card>,
    /// Counts what was said, so that an old timer does not close newer words.
    count: usize,
}

struct Card {
    task: TaskId,
    text: SharedString,
    news: News,
    count: usize,
}

/// What came of a creation, beyond the task itself.
pub(super) enum News {
    Created,
    /// The run is being prepared.
    Launching,
    Launched,
    NotLaunched(Box<Retry>),
    /// Files did not go through.
    Files,
    FilesNotLaunched,
}

impl News {
    fn key(&self) -> &'static str {
        match self {
            News::Created => "ui.new.said.created",
            News::Launching => "ui.new.said.launching",
            News::Launched => "ui.new.said.launched",
            News::NotLaunched(_) => "ui.new.said.not_launched",
            News::Files => "ui.new.said.files",
            News::FilesNotLaunched => "ui.new.said.files_not_launched",
        }
    }

    /// Nothing is left to do or to wait for: the card may go away by itself.
    fn is_well(&self) -> bool {
        matches!(self, News::Created | News::Launched)
    }
}

impl Said {
    /// Returns the number of these words. `None`: the human closed the card of a launch that
    /// then went well, there is nothing more to say.
    fn add(&mut self, task: TaskId, text: SharedString, news: News) -> Option<usize> {
        let before = self.cards.len();
        self.cards.retain(|card| card.task != task);
        if matches!(news, News::Launched) && self.cards.len() == before {
            return None;
        }
        self.count += 1;
        let count = self.count;
        self.cards.push(Card {
            task,
            text,
            news,
            count,
        });
        Some(count)
    }

    fn take(&mut self, count: usize) -> Option<Card> {
        let at = self.cards.iter().position(|card| card.count == count)?;
        Some(self.cards.remove(at))
    }
}

pub(super) fn say(
    shell: &mut Shell,
    task: TaskId,
    title: String,
    news: News,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let text = trf(news.key(), &[("name", title)]);
    let well = news.is_well();
    if let Some(count) = shell.new_task.said.add(task, text, news)
        && well
    {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAID_FOR).await;
            let _ = this.update(cx, |shell, cx| {
                if shell.new_task.said.take(count).is_some() {
                    cx.notify();
                }
            });
        })
        .detach();
    }
    cx.notify();
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let cards = &shell.new_task.said.cards;
    if cards.is_empty() {
        return None;
    }
    let cards: Vec<_> = (cards.iter())
        .map(|card| {
            // One task keeps its card while its launch goes on: only the words change.
            let id = SharedString::from(format!("said-{}", card.task));
            appear(id, MENU, render_card(card, cx))
        })
        .collect();
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(12.))
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .children(cards),
    )
}

fn render_card(card: &Card, cx: &mut Context<Shell>) -> Stateful<Div> {
    let count = card.count;
    let sign = matches!(card.news, News::Launching)
        .then(|| spinner(("new-task-launching", count)).into_any_element());
    let again = matches!(card.news, News::NotLaunched(_)).then(|| {
        let label = tr("ui.new.said.again");
        with_tooltip(said_action(("new-task-again", count), label.clone()), label)
            .child(icon(AppIcon::Play, ICON))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(card) = this.new_task.said.take(count)
                    && let News::NotLaunched(retry) = card.news
                {
                    launching::again(this, *retry, cx);
                }
            }))
    });
    let task = card.task.clone();
    let label = tr("ui.new.said.open");
    let open = with_tooltip(said_action(("new-task-open", count), label.clone()), label)
        .child(icon(AppIcon::OpenTask, ICON))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.new_task.said.take(count);
            this.open_task(&task, window, cx);
        }));
    let close = said_action(("new-task-said-close", count), tr("ui.icons.close"))
        .child(icon(AppIcon::Close, ICON_SMALL))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.new_task.said.take(count);
            cx.notify();
        }));
    let actions = again.into_iter().chain([open, close]);
    said_card_signed(("new-task-said", count), sign, card.text.clone(), actions)
}

#[cfg(test)]
mod tests {
    use super::{News, Said};
    use honeypot_core::TaskId;

    #[test]
    fn a_card_follows_its_launch_and_hides_no_other() {
        let (a, b) = (TaskId::from("a"), TaskId::from("b"));
        let mut said = Said::default();
        said.add(a.clone(), "a".into(), News::FilesNotLaunched);
        let waiting = said.add(b.clone(), "b".into(), News::Launching).unwrap();
        assert_eq!(said.cards.len(), 2);
        let done = said.add(b.clone(), "b".into(), News::Launched).unwrap();
        assert_eq!(said.cards.len(), 2, "the same card says how it ended");
        assert!(said.take(waiting).is_none(), "an old timer closes nothing");
        assert!(said.take(done).is_some());
        assert_eq!(said.cards[0].task, a);
    }

    #[test]
    fn a_closed_card_comes_back_only_when_something_is_left_to_do() {
        let task = TaskId::from("a");
        let mut said = Said::default();
        let card = said.add(task.clone(), "a".into(), News::Launching).unwrap();
        said.take(card);
        assert!(said.add(task.clone(), "a".into(), News::Launched).is_none());
        assert!(said.add(task, "a".into(), News::FilesNotLaunched).is_some());
    }

    #[test]
    fn only_what_went_well_goes_away_by_itself() {
        assert!(News::Created.is_well() && News::Launched.is_well());
        for news in [News::Launching, News::Files, News::FilesNotLaunched] {
            assert!(!news.is_well());
        }
    }
}
