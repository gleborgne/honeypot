//! The team of a task: the one HoneyPot offers for a plan, the agents at work and who waits for
//! whom, one that failed, two versions of a file, and what a finished team leaves.
//!
//! Pure functions of what the service answers (`honeypot_core::team_view`). They return ready
//! sentences, counts and choices, never a layout: the PC and the phone draw them and add no word.

use honeypot_core::team_view::TeamView;

mod asked;
mod compare;
mod down;
mod hand_back;
mod head;
mod names;
mod offer;
mod phone;
mod shared;
mod steer;
mod timeline;
mod versions;

pub(crate) use asked::versions_path;
pub use asked::{
    Leads, TeamAsk, is_offered_beside, is_plan_gate, offer_notes_stay, offer_sentence, offered,
    team_ask, team_sentence, what_leads,
};
pub use compare::{
    CodeLine, Comparison, Instead, Keep, ReadVersions, Say, Settle, Side, Unite, comparison,
};
pub use down::{Choice, DownCard, Weight, down_cards};
pub use hand_back::{HandBackCard, HandBackLine, hand_backs};
pub use head::{TeamHead, offer_head, team_head};
pub use names::{names_list, short_model};
pub use offer::{ModelChoice, Offer, OfferPart, Picks, answer, model_choices, offer};
pub use phone::{AgentCard, AgentGroup, AgentState, team_groups};
pub use shared::{Compare, SharedCard, shared_cards};
pub use steer::{Steer, steer};
pub use timeline::{HourMark, Lane, LaneKind, MIN_SEGMENT, NOW_AT, Segment, Timeline, timeline};
pub use versions::{VersionsAsked, VersionsCard, versions_asked, versions_card};

/// Everything a screen says of a team, in the order it is read.
#[derive(Debug, Clone, PartialEq)]
pub struct TeamPage {
    /// The agents whose failure waits for a choice of the human: amber, first.
    pub down: Vec<DownCard>,
    /// The file the human must settle now: amber too. One at a time.
    pub versions: Option<VersionsCard>,
    pub timeline: Timeline,
    /// The files two copies change. They ask for nothing.
    pub shared: Vec<SharedCard>,
    /// What each finished agent said and changed, the last one first.
    pub hand_backs: Vec<HandBackCard>,
}

pub fn team_page(view: &TeamView) -> TeamPage {
    TeamPage {
        down: down_cards(view),
        versions: versions_card(view),
        timeline: timeline(view),
        shared: shared_cards(view),
        hand_backs: hand_backs(view),
    }
}

/// The team takes the page of its task: the human started it from a plan, and it still works.
/// Once over, the task shows its result and the team has a tab of its own ([`has_tab`]).
pub fn fills_the_page(view: &TeamView) -> bool {
    view.planned && !view.over
}

/// The tab "Team" exists once the team is over.
pub fn has_tab(view: &TeamView) -> bool {
    view.over
}

#[cfg(test)]
mod tests;
