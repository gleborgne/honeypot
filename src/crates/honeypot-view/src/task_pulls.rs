//! The pull requests of one task: those still open, then the trace of those that are over.

use honeypot_core::TaskId;
use honeypot_core::pull_request::{PastPull, ProjectPulls, PullEnd};
use honeypot_i18n::{tr, trn};

use crate::project_sheet::pulls::{Sign, open_words_of, signs};
use crate::style::AppIcon;
use crate::viewmodel::TagKind;

/// A pull request of the task, on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRow {
    pub title: String,
    /// "#12 → main".
    pub route: String,
    pub branch: String,
    pub url: String,
    pub signs: Vec<Sign>,
    /// Merged or closed.
    pub over: bool,
    /// "Open on GitHub".
    pub open: String,
}

/// The rows of a task, from what is known of its projects: the open ones first.
pub fn of_task<'a>(
    task: &TaskId,
    projects: impl IntoIterator<Item = &'a ProjectPulls>,
) -> Vec<PullRow> {
    let (mut open, mut over) = (Vec::new(), Vec::new());
    for all in projects {
        let own = all.pulls.iter().filter(|p| p.task == *task);
        open.extend(own.map(|followed| {
            let pull = &followed.pull;
            PullRow {
                title: titled(&pull.title, &followed.task_title),
                route: format!("#{} → {}", pull.number, pull.target),
                branch: pull.branch.clone(),
                url: pull.url.clone(),
                signs: signs(followed),
                over: false,
                open: open_words_of(&pull.url),
            }
        }));
        over.extend(all.past.iter().filter(|p| p.task == *task).map(past_row));
    }
    open.extend(over);
    open
}

fn titled(title: &str, task: &str) -> String {
    match title.trim().is_empty() {
        true => task.to_owned(),
        false => title.to_owned(),
    }
}

fn past_row(past: &PastPull) -> PullRow {
    let (icon, key, kind) = match past.end {
        Some(PullEnd::Merged) => (AppIcon::Merge, "ui.thread.git.pull.merged", TagKind::Ok),
        Some(PullEnd::Closed) => (AppIcon::Close, "ui.thread.git.pull.closed", TagKind::Info),
        None => (AppIcon::Check, "ui.thread.git.pull.over", TagKind::Info),
    };
    PullRow {
        title: titled(&past.title, &past.branch),
        route: format!("#{} → {}", past.number, past.target),
        branch: past.branch.clone(),
        url: past.url.clone(),
        signs: vec![Sign {
            icon,
            text: tr(key),
            kind,
        }],
        over: true,
        open: open_words_of(&past.url),
    }
}

/// "1 pull request open", for the closed section. `None`: none is open.
pub fn note(rows: &[PullRow]) -> Option<String> {
    let open = rows.iter().filter(|row| !row.over).count();
    (open > 0).then(|| trn("ui.sheet.pulls", open))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::pull_request::{FollowedPull, PullRequest};
    use honeypot_i18n::use_locale_here;
    use jiff::Timestamp;

    fn pull(task: &str, number: u64) -> FollowedPull {
        let pull = PullRequest {
            number,
            url: format!("https://github.com/a/b/pull/{number}"),
            target: "main".into(),
            ..PullRequest::default()
        };
        FollowedPull::new(task.into(), "Keys".into(), pull)
    }

    #[test]
    fn a_task_shows_its_own_open_first_then_those_that_are_over() {
        let _speak = use_locale_here("en");
        let at = Timestamp::UNIX_EPOCH;
        let all = ProjectPulls {
            pulls: vec![pull("t", 3), pull("other", 4)],
            past: vec![
                PastPull::new(&pull("t", 1), Some(PullEnd::Merged), at),
                PastPull::new(&pull("other", 2), None, at),
            ],
            ..ProjectPulls::default()
        };
        let rows = of_task(&"t".into(), [&all]);
        let said: Vec<_> = rows.iter().map(|r| (r.route.as_str(), r.over)).collect();
        assert_eq!(said, [("#3 → main", false), ("#1 → main", true)]);
        assert_eq!(
            rows[0].title, "Keys",
            "without a title, the one of the task"
        );
        assert_eq!(rows[0].open, "Open on GitHub");
        assert_eq!(rows[1].signs[0].text, "Merged");
        assert_eq!(note(&rows).as_deref(), Some("1 open pull request"));
        assert_eq!(note(&rows[1..]), None);
    }
}
