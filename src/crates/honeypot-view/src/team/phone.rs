//! The agents of a team on the phone: cards in groups, where the PC draws a timeline.

use honeypot_core::projection::LaneState;
use honeypot_core::team_view::{TeamMember, TeamView};
use honeypot_i18n::{tr, trf};

use super::down::down_cards;
use super::names::{member_name, say_named};
use super::timeline::state_words;
use crate::board::{done_words, full_stop, span_words};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentState {
    Works,
    Waits,
    Done,
    Failed,
}

/// One agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCard {
    pub id: String,
    pub name: String,
    pub state: AgentState,
    /// "34 min": from its start to now, or to its end.
    pub time: Option<String>,
    /// "Writes the search. 1 of 5 done", "Waits for Écran", what it did and what is left.
    pub words: String,
    /// "Open the conversation of Écran".
    pub open: String,
    /// The card in one sentence, for a screen reader.
    pub spoken: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentGroup {
    /// "At work". `None`: everybody together, under the card of a failure.
    pub title: Option<String>,
    pub agents: Vec<AgentCard>,
}

/// Who works, who waits, who is done. Under an agent that failed the team is one list: the choice
/// is about all of them.
pub fn team_groups(view: &TeamView) -> Vec<AgentGroup> {
    let together = !down_cards(view).is_empty();
    let mut members: Vec<&TeamMember> = view.agents.iter().collect();
    // The one that leads comes after those it waits for.
    members.sort_by_key(|member| match (state(member), member.leads) {
        (AgentState::Done, _) => 2,
        (_, true) => 1,
        (_, false) => 0,
    });
    let card = |member: &TeamMember| card(view, member, together);
    if together {
        let agents = members.into_iter().map(card).collect();
        return vec![AgentGroup {
            title: None,
            agents,
        }];
    }
    let groups = [
        (AgentState::Works, "ui.team.phone.works"),
        (AgentState::Waits, "ui.team.phone.waits"),
        (AgentState::Failed, "ui.team.phone.failed"),
        (AgentState::Done, "ui.team.phone.done"),
    ];
    (groups.into_iter())
        .map(|(of, title)| AgentGroup {
            title: Some(tr(title)),
            agents: (members.iter())
                .filter(|member| state(member) == of)
                .map(|member| card(member))
                .collect(),
        })
        .filter(|group| !group.agents.is_empty())
        .collect()
}

/// It does something now, as its row in the timeline says. One that waits for another agent, a
/// permission or a quota is alive, and not at work.
pub(super) fn is_at_work(member: &TeamMember) -> bool {
    member.status.is_live() && state(member) == AgentState::Works
}

/// One that did not start yet waits.
fn state(member: &TeamMember) -> AgentState {
    match member.spans.last().map(|span| &span.state) {
        Some(LaneState::Working) => AgentState::Works,
        Some(LaneState::Waiting { .. }) | None => AgentState::Waits,
        Some(LaneState::Done) => AgentState::Done,
        Some(LaneState::Failed) => AgentState::Failed,
    }
}

fn card(view: &TeamView, member: &TeamMember, together: bool) -> AgentCard {
    let name = member_name(member);
    let state = state(member);
    let words = match state {
        AgentState::Waits => state_words(view, member),
        AgentState::Works => with_count(&state_words(view, member), member),
        AgentState::Failed => with_count(&tr("ui.team.phone.failed"), member),
        AgentState::Done => done(member, together),
    };
    AgentCard {
        id: member.id.clone(),
        state,
        time: time(view, member, state),
        open: say_named("ui.team.lane.open", &name),
        spoken: trf(
            "ui.team.lane.spoken",
            &[("name", name.clone()), ("state", words.clone())],
        ),
        name,
        words,
    }
}

/// "Writes the search. 1 of 5 done".
fn with_count(words: &str, member: &TeamMember) -> String {
    match member.total {
        0 => words.to_owned(),
        total => format!("{} {}", full_stop(words), done_words(member.done, total)),
    }
}

/// What it says it did, and what is left. Among the others, only that it finished.
fn done(member: &TeamMember, together: bool) -> String {
    let said = member.hand_back.as_ref().map(|record| &record.hand_back);
    let did = said
        .and_then(|said| said.done.first())
        .filter(|_| !together)
        .map_or_else(
            || full_stop(&tr("ui.team.phone.done")),
            |text| full_stop(text),
        );
    let left = said.and_then(|said| match said.left.first() {
        Some(left) => Some(trf(
            "ui.team.phone.left",
            &[("what", full_stop(left.trim()))],
        )),
        // Said only by an agent that wrote something: else nobody knows.
        None => (!said.done.is_empty() || !said.risks.is_empty())
            .then(|| tr("ui.team.phone.nothing_left")),
    });
    let words: Vec<String> = std::iter::once(did).chain(left).collect();
    words.join(" ")
}

fn time(view: &TeamView, member: &TeamMember, state: AgentState) -> Option<String> {
    let first = member.spans.first()?;
    let last = member.spans.last()?;
    let end = match state {
        AgentState::Done | AgentState::Failed => last.from,
        AgentState::Works | AgentState::Waits => view.now,
    };
    span_words(first.from, end)
}
