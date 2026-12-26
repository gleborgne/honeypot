//! What a card calls a task, its projects and what it follows.

use honeypot_client::board::BoardTask;
use honeypot_i18n::tr;

/// The name of what a task is linked to, and how many others: "inwink-front", "Sites +1".
pub fn linked_text(task: &BoardTask) -> String {
    let project = || {
        let id = task.own_projects.first()?;
        let name = task.project_name.clone().filter(|n| !n.is_empty());
        Some(name.unwrap_or_else(|| id.to_string()))
    };
    let Some(name) = project().or_else(|| task.group_names.first().cloned()) else {
        return tr("ui.board.no_project");
    };
    match task.own_projects.len() + task.groups.len() {
        0 | 1 => name,
        n => format!("{name} +{}", n - 1),
    }
}

/// The name to show for what a run follows: an agent alone reads as its name.
pub fn launcher_name(orchestration: &str) -> &str {
    honeypot_config::single_agent(orchestration).unwrap_or(orchestration)
}

/// Two letters for a task too narrow for its title: "Refacto perf, vague 2" gives "RP".
pub fn initials(title: &str) -> String {
    let mut words = title
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty());
    let letters: String = match (words.next(), words.next()) {
        (Some(first), Some(second)) => first
            .chars()
            .take(1)
            .chain(second.chars().take(1))
            .collect(),
        (Some(only), None) => only.chars().take(2).collect(),
        _ => "?".into(),
    };
    letters.to_uppercase()
}
