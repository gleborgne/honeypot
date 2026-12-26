//! What the sentences call the agents, and the small words around their names.

use honeypot_core::team_view::{TeamAgent, TeamMember, TeamView};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::board::{agent_name, at_words};
use crate::thread::harness_title;
use crate::thread::session::model_name;
use crate::viewmodel::local_clock;

/// French leaves out a letter before them: "la version d'Écran", "la version de Service".
const VOWELS: &str = "aeiouyàâäéèêëîïôöùûüœæ";

/// "Écran"; the agent that leads the others, without a name of its own, is "Supervisor".
pub(super) fn member_name(member: &TeamMember) -> String {
    let label = member.label.as_deref().filter(|l| !l.trim().is_empty());
    match label.is_some() || !member.leads {
        true => agent_name(label, &member.id),
        false => tr("ui.team.supervisor"),
    }
}

/// The name of an agent from its running id.
pub(super) fn name_of(view: &TeamView, id: &str) -> String {
    let known = view.agents.iter().find(|member| member.id == id);
    known.map_or_else(|| agent_name(None, id), member_name)
}

/// The agents these ids stand for, each one once.
pub(super) fn names_of(view: &TeamView, ids: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        let name = name_of(view, id);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// "Écran", "Écran and Service", "Écran, Service and Textes". Empty without a name.
pub fn names_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => trf(
            "ui.glance.two_names",
            &[("first", first.join(", ")), ("second", last.clone())],
        ),
    }
}

/// `{key}_single` for one name, `{key}` for more: only the verb changes. No name: `None`.
pub(super) fn say_of(key: &str, names: &[String]) -> Option<String> {
    let form = match names.len() {
        0 => return None,
        1 => "_single",
        _ => "",
    };
    let names = names_list(names);
    Some(trf(&format!("{key}{form}"), &[("names", names)]))
}

/// A sentence with "of %{name}": `{key}_vowel` where French says "d'" instead of "de".
pub(super) fn say_named(key: &str, name: &str) -> String {
    let first = name.chars().next().and_then(|c| c.to_lowercase().next());
    let key = match first.is_some_and(|c| VOWELS.contains(c)) {
        true => format!("{key}_vowel"),
        false => key.to_owned(),
    };
    trf(&key, &[("name", name.to_owned())])
}

/// "11:07" today, else with its day: beside the title of a card.
pub(super) fn hour_of(at: Timestamp, now: Timestamp) -> String {
    let day = |at: Timestamp| at.to_zoned_datetime(TimeZone::system()).date();
    match day(at) == day(now) {
        true => local_clock(at),
        false => at_words(at, now),
    }
}

/// "Sonnet", "Opus 4.1": the model without the name of its maker. Another name as it is.
pub fn short_model(model: &str) -> String {
    let name = model_name(model);
    match name.strip_prefix("Claude ") {
        Some(short) => short.to_owned(),
        None => name,
    }
}

/// What an agent runs on: its model, else the program that chooses one. `None`: not known.
pub(super) fn runs_on(agent: &TeamAgent) -> Option<String> {
    let model = agent.model.as_deref().filter(|m| !m.trim().is_empty());
    model
        .map(short_model)
        .or_else(|| agent.harness.map(|h| harness_title(&h.to_string())))
}
