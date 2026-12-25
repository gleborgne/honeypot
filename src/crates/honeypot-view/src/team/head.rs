//! The bar at the top of a task with a team: who works, what each one did, or what waits for the
//! human while the others go on.

use honeypot_core::AgentRunStatus;
use honeypot_core::team_view::{TeamMember, TeamView};
use honeypot_i18n::{tr, trn};

use super::down::{down_cards, standing};
use super::names::{member_name, say_of};
use super::versions::versions_card;
use crate::board::done_words;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamHead {
    /// "2 agents at work", "Waits for your answer", "Your turn".
    pub title: String,
    /// "Écran: 1 of 5 done. Service: 2 of 6 done", "Écran goes on".
    pub beside: Option<String>,
    /// Amber: the team asks the human something.
    pub asks: bool,
}

/// The head of a task whose plan can be shared out.
pub fn offer_head() -> TeamHead {
    TeamHead {
        title: tr("ui.board.group.your_turn"),
        beside: Some(tr("ui.team.head.plan_ready")),
        asks: true,
    }
}

/// `None`: the team is over, or nobody works for a reason that is not about the team (a pause, a
/// quota, a permission). The usual head of the task says it.
pub fn team_head(view: &TeamView) -> Option<TeamHead> {
    if view.over {
        return None;
    }
    if !down_cards(view).is_empty() || versions_card(view).is_some() {
        return Some(TeamHead {
            title: tr("ui.talk.state.asks"),
            beside: go_on(view),
            asks: true,
        });
    }
    let at_work = |member: &&TeamMember| member.status == AgentRunStatus::Running;
    let working: Vec<&TeamMember> = view.agents.iter().filter(at_work).collect();
    if working.is_empty() {
        return None;
    }
    let counts: Vec<String> = working.iter().filter_map(|m| count(m)).collect();
    Some(TeamHead {
        title: trn("ui.team.head.at_work", working.len()),
        beside: (!counts.is_empty()).then(|| counts.join(". ")),
        asks: false,
    })
}

/// "Écran: 1 of 5 done". `None`: nothing in the plans is its own.
fn count(member: &TeamMember) -> Option<String> {
    let count = [
        ("who", member_name(member)),
        ("what", done_words(member.done, member.total)),
    ];
    (member.total > 0).then(|| honeypot_i18n::trf("ui.glance.agent.own_words", &count))
}

/// "Écran goes on"; when nobody does, who finished.
fn go_on(view: &TeamView) -> Option<String> {
    let (going, done) = standing(view);
    say_of("ui.team.going_on", &going).or_else(|| say_of("ui.team.finished", &done))
}
