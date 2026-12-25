//! What the page of a task knows of its team: the one HoneyPot offers, the one at work, the models
//! the human picked, the comparison on screen; and the gestures on their way.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use honeypot_core::team_view::{TeamProposal, TeamView};
use honeypot_core::{RequestId, TaskId};

use super::home_state::known;
use crate::app::Shell;
use crate::screens::cut_notice;
use honeypot_client::{ClientError, ClientResult, ServiceClient, WhichVersions};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::team::{self as model, DownCard, Picks, ReadVersions};

/// What a gesture settles. The buttons of one of these answer the same thing: one at a time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Offer,
    /// An agent that failed, and which failure: what was answered to one says nothing of the next.
    Down(String, Option<RequestId>),
    /// The two versions of this request.
    Settle(RequestId),
}

impl Key {
    pub(super) fn down(card: &DownCard) -> Self {
        Self::Down(card.agent.clone(), card.request.clone())
    }
}

#[derive(Debug, Clone)]
pub(super) enum Step {
    /// The button pressed, by its id.
    Sending(SharedString),
    /// It worked, and what is on screen does not say it yet: the buttons do not come back.
    Sent(SharedString, Instant),
    Failed(SharedString),
}

/// After this time without news, the buttons of a gesture come back.
const NO_NEWS: Duration = Duration::from_secs(10);

/// Two versions of a file, over the page of the team.
pub(super) struct Compare {
    pub(super) which: WhichVersions,
    pub(super) read: Option<ReadVersions>,
    pub(super) reading: bool,
    /// Why they could not be read.
    pub(super) failed: Option<SharedString>,
    /// The human opened the file to unite.
    pub(super) opened: bool,
    /// The team moved since the last reading.
    pub(super) stale: bool,
    /// "Say what to keep".
    pub(super) words: Option<Entity<InputState>>,
    pub(super) focus: FocusHandle,
    /// The button that opened it.
    pub(super) from: SharedString,
    pub(super) scrolls: [UniformListScrollHandle; 2],
}

impl Compare {
    /// For a screen reader: the file, or that it is being read.
    pub(super) fn name(&self) -> SharedString {
        match &self.read {
            Some(read) => read.title().into(),
            None => tr("ui.team.compare.reading"),
        }
    }

    /// The answer to `request` is about what is on screen. The human may have opened two other
    /// versions before it came.
    pub(super) fn is_about(&self, request: &RequestId) -> bool {
        let read = self.read.as_ref().and_then(ReadVersions::request);
        self.which.is_settled_by(request) || read == Some(request)
    }
}

#[derive(Default)]
pub(super) struct TeamData {
    pub(super) proposal: Option<TeamProposal>,
    pub(super) view: Option<TeamView>,
    pub(super) picks: Picks,
    pub(super) compare: Option<Compare>,
    pub(super) scroll: ScrollHandle,
    /// The parts of the offer, between its title and its buttons.
    pub(super) parts_scroll: ScrollHandle,
    steps: HashMap<Key, Step>,
    /// The buttons the keyboard comes back to, by their id.
    handles: HashMap<SharedString, FocusHandle>,
}

impl TeamData {
    /// The button whose answer is on its way.
    fn pressed(&self, key: &Key) -> Option<&SharedString> {
        match self.steps.get(key)? {
            Step::Sending(button) => Some(button),
            Step::Sent(button, at) if at.elapsed() < NO_NEWS => Some(button),
            Step::Sent(..) | Step::Failed(_) => None,
        }
    }

    pub(super) fn is_busy(&self, key: &Key) -> bool {
        self.pressed(key).is_some()
    }

    /// The handle of a button that opens a comparison.
    pub(super) fn handle(&mut self, id: &SharedString, cx: &App) -> FocusHandle {
        let new = || cx.focus_handle().tab_index(0).tab_stop(true);
        self.handles.entry(id.clone()).or_insert_with(new).clone()
    }

    /// The human goes to another task: what they were reading is read again when they return.
    pub(super) fn leave(&mut self) {
        self.compare = None;
        self.handles.clear();
    }

    /// The field keeps its hint from its creation.
    pub(super) fn forget_example(&mut self, cx: &App) {
        if let Some(compare) = &mut self.compare {
            compare
                .words
                .take_if(|words| words.read(cx).value().is_empty());
        }
    }

    fn take(&mut self, proposal: Option<Option<TeamProposal>>, view: Option<Option<TeamView>>) {
        if let Some(proposal) = proposal {
            let plan =
                |p: &Option<TeamProposal>| p.as_ref().map(|p| (p.document.clone(), p.version));
            if plan(&proposal) != plan(&self.proposal) {
                self.picks.clear();
                self.steps.remove(&Key::Offer);
            }
            self.proposal = proposal;
        }
        let Some(view) = view else {
            return;
        };
        let moved = match (&self.view, &view) {
            (Some(old), Some(new)) => moved(old, new),
            (old, new) => old.is_some() != new.is_some(),
        };
        if let Some(compare) = self.compare.as_mut().filter(|_| moved) {
            compare.stale = true;
        }
        if view.is_none() {
            self.compare = None;
        }
        let down = view.as_ref().map(model::down_cards).unwrap_or_default();
        self.steps.retain(|key, step| match (key, step) {
            (Key::Down(..), Step::Sent(..) | Step::Failed(_)) => {
                down.iter().any(|card| Key::down(card) == *key)
            }
            _ => true,
        });
        self.view = view;
    }
}

/// Something of the team changed that the comparison says.
fn moved(old: &TeamView, new: &TeamView) -> bool {
    let states = |view: &TeamView| -> Vec<_> { view.agents.iter().map(|a| a.status).collect() };
    old.execution != new.execution
        || old.versions != new.versions
        || old.without_supervisor != new.without_supervisor
        || states(old) != states(new)
}

/// Reads the team of the open task. Through the cache: it never waits. Its tab comes and goes with
/// the end of the team.
pub(super) fn read(shell: &mut Shell, client: &dyn ServiceClient, task: &TaskId) {
    let proposal = known(shell, client.team_proposal(task));
    let view = known(shell, client.team(task, None));
    let team = shell.thread.team_mut();
    team.take(proposal, view);
    let over = team.view.as_ref().is_some_and(model::has_tab);
    if shell.thread.tabs().open().any(|tab| *tab == Tab::Team) != over {
        shell.thread.change_tabs(|tabs| tabs.with_team(over));
    }
}

fn why(error: &ClientError) -> SharedString {
    match error {
        ClientError::Loading => tr("ui.sent.no_reply"),
        error => error.to_string().into(),
    }
}

/// Asks the service of the open task, off the UI thread. `pressed` says it is on its way, and the
/// other buttons of `key` wait; a late answer goes to the task that asked. `done` runs only when
/// it worked.
pub(super) fn ask<T: Send + 'static>(
    shell: &mut Shell,
    (key, pressed): (Key, SharedString),
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, &TaskId) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, &TaskId, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let team = shell.thread.team_mut();
    if team.is_busy(&key) {
        return;
    }
    team.steps
        .insert(key.clone(), Step::Sending(pressed.clone()));
    let asked = task.clone();
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| Ok(job(client, &asked)),
        move |shell, result, window, cx| {
            let step = match result {
                Ok(value) => {
                    done(shell, &task, value, window, cx);
                    // The comparison closes, or says itself what comes next.
                    let settles = matches!(key, Key::Settle(_));
                    (!settles).then(|| Step::Sent(pressed, Instant::now()))
                }
                Err(error) => Some(Step::Failed(why(&error))),
            };
            if let Some(team) = shell.thread.team_of(&task) {
                match step {
                    Some(step) => team.steps.insert(key, step),
                    None => team.steps.remove(&key),
                };
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// Opens two versions over the page of the team, the keyboard in them.
pub(super) fn open_compare(
    shell: &mut Shell,
    which: WhichVersions,
    from: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let focus = cx.focus_handle();
    focus.focus(window, cx);
    let team = shell.thread.team_mut();
    // An answer on its way stays so: it cannot be sent twice.
    team.steps
        .retain(|key, step| !matches!((key, step), (Key::Settle(_), Step::Failed(_))));
    team.compare = Some(Compare {
        which,
        read: None,
        reading: false,
        failed: None,
        opened: false,
        stale: false,
        words: None,
        focus,
        from,
        scrolls: Default::default(),
    });
    read_versions(shell, window, cx);
}

/// Other versions of the same file, in the place of those on screen, which stay until the new
/// ones are read.
pub(super) fn compare_instead(
    shell: &mut Shell,
    which: WhichVersions,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(compare) = &mut shell.thread.team_mut().compare else {
        return;
    };
    compare.which = which;
    compare.reading = false;
    compare.scrolls = Default::default();
    // The button pressed goes away with its version.
    compare.focus.focus(window, cx);
    read_versions(shell, window, cx);
}

/// Opens the comparison from another screen: the task, its team, then the two versions.
pub(crate) fn go_compare(
    shell: &mut Shell,
    task: &TaskId,
    which: WhichVersions,
    from: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_task(task, window, cx);
    super::open_tab(shell, Tab::Team, cx);
    open_compare(shell, which, from, window, cx);
}

/// Back to the team, the keyboard on the button that opened the comparison. The page of the task
/// takes it when that button is gone.
pub(super) fn close_compare(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let team = shell.thread.team_mut();
    let Some(compare) = team.compare.take() else {
        return;
    };
    let back = team.handles.get(&compare.from).cloned();
    back.unwrap_or_else(|| shell.thread.focus.clone())
        .focus(window, cx);
    cx.notify();
}

/// Reads the versions on screen, off the UI thread: the service compares files to answer.
pub(super) fn read_versions(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let Some(compare) = &mut shell.thread.team_mut().compare else {
        return;
    };
    if compare.reading {
        return;
    }
    compare.reading = true;
    compare.stale = false;
    compare.failed = None;
    let (asked, wanted, which) = (task.clone(), compare.which.clone(), compare.which.clone());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        // The lines too: a file may be long.
        move |client| Ok(client.versions(&asked, &wanted).map(ReadVersions::new)),
        move |shell, result, _, cx| {
            let team = shell.thread.team_of(&task);
            let compare = team.and_then(|team| team.compare.as_mut());
            let Some(compare) = compare.filter(|compare| compare.which == which) else {
                return;
            };
            compare.reading = false;
            match result {
                Ok(read) => compare.read = Some(read),
                Err(error) => compare.failed = Some(why(&error)),
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// A button that writes: it says when its answer is on its way, and the other buttons of the same
/// choice wait with it.
pub(super) fn gesture(
    shell: &Shell,
    key: &Key,
    (id, label, kind): (SharedString, String, BtnKind),
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let main = kind == BtnKind::Primary;
    let cut = cut_notice::open_is_quiet(shell);
    let face = card_button(button(id.clone(), label, kind))
        // A long name is read whole.
        .h_auto()
        .min_h(px(CARD_BUTTON))
        .py(px(5.))
        .flex_shrink_1()
        .whitespace_normal();
    match shell.thread.team().pressed(key) {
        Some(pressed) if *pressed == id => {
            let turning = spinner(SharedString::from(format!("{id}-sending")));
            card_button(button(id, tr("ui.team.sending"), kind))
                .flex_row_reverse()
                .gap_2()
                .cursor_default()
                .child(turning)
        }
        Some(_) if main => disabled_primary(face),
        Some(_) => disabled(face),
        None if main => cut_notice::writing_main(face, cut, cx, act),
        None => cut_notice::writing(face, cut, cx, act),
    }
}

/// Why the last try failed, next to the buttons that try again.
pub(super) fn failed_line(shell: &Shell, key: &Key) -> Option<Div> {
    match shell.thread.team().steps.get(key) {
        Some(Step::Failed(why)) => Some(red_line(why.clone())),
        _ => None,
    }
}

pub(super) fn red_line(why: SharedString) -> Div {
    let sign = icon_colored(AppIcon::CircleAlert, ICON_SMALL, theme::DANGER);
    div()
        .flex()
        .items_start()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(div().flex_none().mt(px(2.)).child(sign))
        .child(div().min_w_0().child(why))
}
