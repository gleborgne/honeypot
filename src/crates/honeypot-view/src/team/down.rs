//! An agent of the team, or its supervisor, failed: what happened, what goes on, and the choices
//! of the human with what each one does.

use honeypot_core::team_view::{MemberDown, TeamMember, TeamView};
use honeypot_core::{AgentRunStatus, RequestId, TeamChoice};
use honeypot_i18n::{tr, trf, trn};

use super::names::{hour_of, member_name, say_named, say_of};
use super::phone::is_at_work;
use crate::board::{full_stop, upper_first};

/// Amber: nothing about this agent goes on without the human.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownCard {
    pub agent: String,
    /// The request a choice answers: what else shows it can leave it out.
    pub request: Option<RequestId>,
    /// "Service failed", "The supervisor failed".
    pub title: String,
    /// "11:07".
    pub at: String,
    /// The reason, what the others do, and what is kept.
    pub text: String,
    pub choices: Vec<Choice>,
}

/// A button, and the line that says what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub choice: TeamChoice,
    pub label: String,
    pub weight: Weight,
    /// "Restart: Service goes on in its copy."
    pub does: String,
}

/// How much a button stands out. One `Main` at most per card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Main,
    Plain,
    Quiet,
}

/// The failures the human must settle. One that was settled, or that nobody can settle now, has
/// no card: the timeline says it.
pub fn down_cards(view: &TeamView) -> Vec<DownCard> {
    let members = view.agents.iter();
    let down = members.filter_map(|member| Some((member, member.down.as_ref()?)));
    down.filter(|(_, down)| !down.choices.is_empty())
        .map(|(member, down)| card(view, member, down))
        .collect()
}

fn card(view: &TeamView, member: &TeamMember, down: &MemberDown) -> DownCard {
    let name = member_name(member);
    let named = [("name", name.clone())];
    let (title, kept) = match member.leads {
        true => (tr("ui.team.down.supervisor"), kept_of_all(view)),
        false => (
            trf("ui.team.down.agent", &named),
            Some(say_named("ui.team.down.kept", &name)),
        ),
    };
    let reason = full_stop(&upper_first(&reason_line(&down.what.reason)));
    let text = [Some(reason).filter(|r| !r.is_empty()), others(view), kept];
    let choices = down.choices.iter();
    DownCard {
        agent: member.id.clone(),
        request: down.request.clone(),
        title,
        at: hour_of(down.what.at, view.now),
        text: text.into_iter().flatten().collect::<Vec<_>>().join(" "),
        choices: choices
            .map(|choice| button(*choice, member.leads, &name, down.remaining))
            .collect(),
    }
}

/// The first line of the reason: what an agent wrote may be long.
fn reason_line(reason: &str) -> String {
    let line = reason.lines().map(str::trim).find(|line| !line.is_empty());
    line.unwrap_or_default().to_owned()
}

/// "Écran goes on, Textes has finished." `None`: nobody else.
fn others(view: &TeamView) -> Option<String> {
    let (going, done) = standing(view);
    let parts = [
        say_of("ui.team.going_on", &going),
        say_of("ui.team.finished", &done),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| full_stop(&parts.join(", ")))
}

/// The names of the agents that go on, and of those that finished. Not the supervisor.
pub(super) fn standing(view: &TeamView) -> (Vec<String>, Vec<String>) {
    let named = |keep: &dyn Fn(&TeamMember) -> bool| {
        let members = view.agents.iter().filter(|m| !m.leads && keep(m));
        members.map(member_name).collect()
    };
    (
        named(&|m| is_at_work(m) && !is_waiting_for_a_choice(m)),
        named(&|m| m.status == AgentRunStatus::Succeeded),
    )
}

fn is_waiting_for_a_choice(member: &TeamMember) -> bool {
    let down = member.down.as_ref();
    down.is_some_and(|down| !down.choices.is_empty())
}

/// "Their work is kept in their copies." `None`: no other agent worked.
fn kept_of_all(view: &TeamView) -> Option<String> {
    let others = view.agents.iter().filter(|m| !m.leads).count();
    (others > 0).then(|| tr("ui.team.down.kept_all"))
}

fn button(choice: TeamChoice, leads: bool, name: &str, remaining: u32) -> Choice {
    let named = [("name", name.to_owned())];
    let (label, weight, does) = match (choice, leads) {
        (TeamChoice::Restart, true) => (
            tr("ui.team.down.restart_supervisor"),
            Weight::Main,
            tr("ui.team.down.restart_supervisor.does"),
        ),
        (TeamChoice::Restart, false) => (
            trf("ui.team.down.restart", &named),
            Weight::Main,
            trf("ui.team.down.restart.does", &named),
        ),
        (TeamChoice::LetSupervisor, _) => (
            tr("ui.team.down.let_supervisor"),
            Weight::Plain,
            trf("ui.team.down.let_supervisor.does", &named),
        ),
        (TeamChoice::WithoutIt, true) => (
            tr("ui.team.down.without"),
            Weight::Quiet,
            tr("ui.team.down.without_supervisor.does"),
        ),
        (TeamChoice::WithoutIt, false) => (
            tr("ui.team.down.without"),
            Weight::Quiet,
            match remaining {
                0 => tr("ui.team.down.without.nothing"),
                n => trn("ui.team.down.without.does", n),
            },
        ),
    };
    Choice {
        choice,
        label,
        weight,
        does,
    }
}
