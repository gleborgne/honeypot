//! What is typed on the page, and which of it has to be saved.

use honeypot_client::board::{BoardTask, TaskChange};
use honeypot_client::description::is_dirty;

/// What the page edits.
#[derive(Debug, Clone, Default)]
pub(super) struct Fields {
    pub(super) title: String,
    pub(super) description: String,
    pub(super) criteria: Vec<String>,
}

impl PartialEq for Fields {
    /// Line endings and blank ends do not count.
    fn eq(&self, other: &Self) -> bool {
        self.title.trim() == other.title.trim()
            && !is_dirty(&self.description, &other.description)
            && self.criteria == other.criteria
    }
}

impl Fields {
    pub(super) fn of(task: &BoardTask) -> Self {
        Self {
            title: task.title.clone(),
            description: task.description.clone(),
            criteria: task.success_criteria.clone(),
        }
    }

    /// What to send to go from `self` to `typed`. An empty name is never sent: a task has one.
    pub(super) fn change_to(&self, typed: &Self) -> Option<TaskChange> {
        let title = typed.title.trim();
        let change = TaskChange {
            title: (!title.is_empty() && title != self.title.trim()).then(|| title.to_owned()),
            description: is_dirty(&self.description, &typed.description)
                .then(|| typed.description.clone()),
            criteria: (self.criteria != typed.criteria).then(|| typed.criteria.clone()),
        };
        (change.title.is_some() || change.description.is_some() || change.criteria.is_some())
            .then_some(change)
    }
}

/// The task changed elsewhere, and nothing typed here would be lost by showing it. The board
/// lags behind a save: the text it had before (`seen`) is no news.
pub(super) fn is_news(board: &Fields, seen: &Fields, saved: &Fields, typed: &Fields) -> bool {
    board != seen && board != saved && typed == saved
}

pub(super) fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Fields, is_news};

    fn fields(title: &str, description: &str, criteria: &[&str]) -> Fields {
        Fields {
            title: title.into(),
            description: description.into(),
            criteria: criteria.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let saved = fields("Trier", "a\nb", &["x"]);
        assert!(
            saved
                .change_to(&fields("Trier ", "a\r\nb\n", &["x"]))
                .is_none()
        );
        let change = saved.change_to(&fields("", "a\nc", &["x"])).unwrap();
        assert_eq!(change.title, None);
        assert_eq!(change.description.as_deref(), Some("a\nc"));
        assert_eq!(change.criteria, None);
        let change = saved.change_to(&fields("Tri", "a\nb", &[])).unwrap();
        assert_eq!(change.title.as_deref(), Some("Tri"));
        assert_eq!(change.criteria, Some(vec![]));
    }

    #[test]
    fn a_change_made_elsewhere_never_drops_what_is_typed() {
        let (old, new) = (fields("a", "", &[]), fields("b", "", &[]));
        // Saved here, the board still has the old text.
        assert!(!is_news(&old, &old, &new, &new));
        // Then it catches up.
        assert!(!is_news(&new, &old, &new, &new));
        // Changed elsewhere.
        assert!(is_news(&new, &old, &old, &old));
        // Changed elsewhere, but something is being typed.
        assert!(!is_news(&new, &old, &old, &fields("ac", "", &[])));
    }
}
