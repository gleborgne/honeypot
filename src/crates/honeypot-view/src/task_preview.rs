//! What the pointer shows over a task of the list: its projects, its whole title, its description,
//! then the request that waits for the human or where the task stands. Short enough to read at a
//! glance: the whole of it, and most answers, are in the task.

use crate::agent_review;
use crate::board::{Group, Row, Tone, is_finished};
use crate::task_mark::has_progress;
use crate::thread::report_name;
use crate::viewmodel::{self, DecisionKind};
use honeypot_client::board::BoardTask;
use honeypot_client::description::without_images;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::{KanbanColumn, ProjectId};
use honeypot_i18n::{tr, trf, trn};

/// Most commands, steps or answers listed.
const ITEMS: usize = 6;
/// Most projects and groups named: each project opens from there.
const LINKS: usize = 12;
/// Most lines and characters of one text.
const TEXT_LINES: usize = 8;
const TEXT_CHARS: usize = 420;
/// The same for one item of a list.
const ITEM_LINES: usize = 3;
const ITEM_CHARS: usize = 160;
/// The same for a description above a request: the request is what the human comes to read.
const BRIEF_LINES: usize = 3;
const BRIEF_CHARS: usize = 200;

/// The same for the request of a finished task.
const REQUEST_LINES: usize = 60;
const REQUEST_CHARS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// Said in grey: why, by whom, what is left out.
    Note(String),
    /// What cannot be undone.
    Warning(String),
    /// Commands or an error, word for word.
    Code(Vec<String>),
    /// The answers offered.
    Choices(Vec<String>),
    /// The steps of a plan, in order.
    Steps(Vec<String>),
}

/// What a finished task left to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// The document that sums it up; the screen loads its text.
    Document(String),
    /// The last sentence of an agent, without a summary.
    Words(String),
    Nothing,
}

/// A project or a group of the task, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    /// The project a click opens. `None`: a group, or words only.
    pub project: Option<ProjectId>,
}

impl Link {
    fn words(name: String) -> Self {
        Self {
            name,
            project: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPreview {
    /// `None`: the task asks for nothing precise.
    pub kind: Option<DecisionKind>,
    pub heading: String,
    /// The time of the row: since when it waits or runs, or when it finished.
    pub when: String,
    /// The projects and groups linked to the task; never empty, it may say "no project".
    pub links: Vec<Link>,
    /// The whole title: the list cuts it.
    pub title: String,
    /// `None` when it says nothing more than the title.
    pub description: Option<String>,
    pub parts: Vec<Part>,
    /// Only for a finished task: it is read before the request.
    pub ending: Option<Ending>,
}

/// The preview of a row. `project_name`: how the screens call a project.
pub fn task_preview(row: &Row, project_name: impl Fn(&ProjectId) -> String) -> TaskPreview {
    let kind = row.decision.as_ref().map(viewmodel::decision_kind);
    let mut parts = match &row.decision {
        Some(decision) => body_parts(&row.task, decision),
        None => Vec::new(),
    };
    let ending = ending(row);
    // "Finished" is the heading already.
    let told = ending.is_some() && row.task.column != KanbanColumn::Cancelled;
    if parts.is_empty() && !told {
        parts = standing(row);
    }
    let reading = crate::board::synthesis::reading(&row.task, row.decision.as_ref()).is_some();
    let others = row.others_to_decide();
    if others > 0 {
        let key = match row.decision {
            Some(_) if !reading => "ui.board.more",
            _ => "ui.glance.to_decide",
        };
        parts.push(Part::Note(trn(key, others)));
    }
    TaskPreview {
        kind,
        heading: tr(if reading {
            "ui.report.title"
        } else {
            kind.map_or(row.group.title_key(), DecisionKind::label_key)
        }),
        when: row.when.clone(),
        links: links(&row.task, project_name),
        title: row.task.title.clone(),
        description: if row.decision.is_some() || !row.task.document_names.is_empty() {
            None
        } else {
            description(row)
        },
        parts,
        ending,
    }
}

fn ending(row: &Row) -> Option<Ending> {
    let over = row.is_over();
    // A task closed before any work has only its request.
    let worked = is_finished(&row.task) || row.task.latest_execution.is_some();
    (over && worked).then(|| ending_of(&row.task))
}

/// The text of the summary itself is not in the board.
fn ending_of(task: &BoardTask) -> Ending {
    match (report_name(task), &task.glance.said) {
        (Some(name), _) => Ending::Document(name.to_owned()),
        (None, Some(said)) => Ending::Words(said.text.clone()),
        (None, None) => Ending::Nothing,
    }
}

/// What the human linked, by name: the projects, then the groups.
fn links(task: &BoardTask, project_name: impl Fn(&ProjectId) -> String) -> Vec<Link> {
    let mut links: Vec<Link> = task
        .own_projects
        .iter()
        .map(|id| Link {
            name: cut(&project_name(id), ITEM_LINES, ITEM_CHARS),
            project: Some(id.clone()),
        })
        .chain(task.group_names.iter().cloned().map(Link::words))
        .collect();
    if links.is_empty() {
        return vec![Link::words(tr("ui.board.no_project"))];
    }
    if links.len() > LINKS {
        links.truncate(LINKS);
        links.push(Link::words("…".into()));
    }
    links
}

fn description(row: &Row) -> Option<String> {
    let whole = without_images(&row.task.description);
    let whole = whole.trim();
    if whole.is_empty() || whole == row.task.title.trim() {
        return None;
    }
    Some(if row.group == Group::YourTurn {
        cut(whole, BRIEF_LINES, BRIEF_CHARS)
    } else if ending(row).is_some() {
        // Alone in its tab, that scrolls.
        cut(whole, REQUEST_LINES, REQUEST_CHARS)
    } else {
        text(whole)
    })
}

/// Where a task without a request stands.
fn standing(row: &Row) -> Vec<Part> {
    let mut parts = Vec::new();
    // The sentence of a draft is the last line of its description, already shown.
    let said = row.group == Group::Later && row.task.description.contains(&row.sentence);
    if !said && !row.sentence.trim().is_empty() {
        parts.push(match row.tone {
            Tone::Alert => Part::Warning(text(&row.sentence)),
            Tone::Plain => Part::Text(text(&row.sentence)),
        });
    }
    if row.group == Group::Moving && has_progress(row) {
        parts.push(Part::Note(row.progress.clone()));
    }
    parts
}

fn body_parts(task: &BoardTask, decision: &Decision) -> Vec<Part> {
    let body = &decision.body;
    let mut parts = Vec::new();
    match body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => {
            let facts = viewmodel::permission_facts(tool, input, None);
            parts.push(Part::Text(viewmodel::wants_text(&facts, agent, tool)));
            let (steps, hidden) = viewmodel::folded_steps(&facts.steps);
            let whole = facts.target.as_deref().unwrap_or(command);
            if !steps.is_empty() {
                parts.push(Part::Code(items(steps.iter().map(|s| s.text.as_str()))));
            } else if !whole.trim().is_empty() {
                parts.push(Part::Code(vec![text(whole)]));
            }
            if hidden > 0 {
                parts.push(Part::Note(trn("ui.permission.reads", hidden)));
            }
            if !reason.trim().is_empty() {
                let reason = [("reason", text(reason))];
                parts.push(Part::Note(trf("ui.inbox.permission.why", &reason)));
            }
            if facts.irreversible {
                parts.push(Part::Warning(tr("ui.permission.irreversible")));
            }
        }
        DecisionBody::Question {
            text: asked,
            options,
        } => {
            push_text(&mut parts, asked);
            if !options.is_empty() {
                parts.push(Part::Choices(items(options.iter().map(String::as_str))));
            }
        }
        DecisionBody::PlanReview { title, steps, .. } => {
            push_text(&mut parts, title);
            if !steps.is_empty() {
                parts.push(Part::Steps(items(steps.iter().map(String::as_str))));
            }
        }
        DecisionBody::DiffReview {
            summary,
            files,
            verdict,
            ..
        } => {
            let rule = viewmodel::quick_review(verdict.as_ref());
            if let Some(notice) = agent_review::notice(Some(task), decision) {
                parts.push(if rule.is_blocked() {
                    Part::Warning(text(&notice))
                } else {
                    Part::Note(notice)
                });
            }
            if viewmodel::quick_review_of(body) == Some(viewmodel::QuickReview::Unchanged) {
                parts.push(Part::Text(crate::board::synthesis::review(task, decision)));
            } else {
                push_text(&mut parts, summary);
            }
            if *files > 0 {
                parts.push(Part::Note(trn("ui.inbox.diff.files", *files)));
            }
        }
        DecisionBody::StepFailure { agent, error } => {
            if let Some(agent) = agent.as_ref().filter(|a| !a.is_empty()) {
                let agent = [("agent", agent.clone())];
                parts.push(Part::Note(trf("ui.inbox.failure.agent", &agent)));
            }
            if !error.trim().is_empty() {
                parts.push(Part::Code(vec![text(error)]));
            }
        }
        // They hold no work: a task never waits for the human because of them.
        DecisionBody::TaskProposal { .. } | DecisionBody::StuckAlert { .. } => {}
    }
    parts
}

fn push_text(parts: &mut Vec<Part>, said: &str) {
    if !said.trim().is_empty() {
        parts.push(Part::Text(text(said)));
    }
}

fn text(said: &str) -> String {
    cut(said, TEXT_LINES, TEXT_CHARS)
}

/// The first items, each one cut; "…" when some are left out.
fn items<'a>(all: impl ExactSizeIterator<Item = &'a str>) -> Vec<String> {
    let more = all.len() > ITEMS;
    let mut shown: Vec<String> = all
        .take(ITEMS)
        .map(|item| cut(item, ITEM_LINES, ITEM_CHARS))
        .collect();
    if more {
        shown.push("…".into());
    }
    shown
}

fn cut(said: &str, lines: usize, chars: usize) -> String {
    let whole = said.trim().lines().collect::<Vec<_>>().join("\n");
    let start = whole.lines().take(lines).collect::<Vec<_>>().join("\n");
    let start: String = start.chars().take(chars).collect();
    if start.len() < whole.len() {
        format!("{}…", start.trim_end())
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::board;
    use honeypot_client::ServiceClient;
    use honeypot_client::board::{BoardClient, DocumentName};
    use honeypot_client::mock::MockClient;
    use jiff::Timestamp;

    fn row(task: &str) -> Row {
        let mock = MockClient::new();
        let (tasks, cards) = (mock.board().unwrap(), mock.kanban().unwrap());
        let inbox = mock.inbox().unwrap();
        let board = board(&tasks, &cards, &inbox, None, Timestamp::now());
        board.find(&task.into()).unwrap().clone()
    }

    fn preview(row: &Row) -> TaskPreview {
        task_preview(row, |id| format!("<{id}>"))
    }

    #[test]
    fn a_question_shows_its_answers() {
        let preview = preview(&row("t-csv"));
        assert_eq!(preview.kind, Some(DecisionKind::Question));
        assert!(matches!(&preview.parts[0], Part::Text(t) if t.contains("UTC")));
        assert!(matches!(&preview.parts[1], Part::Choices(c) if c.len() == 2));
    }

    #[test]
    fn a_deletion_shows_the_command_and_the_warning() {
        let mut row = row("t-dates");
        row.more = 2;
        row.decision.as_mut().unwrap().body = DecisionBody::Permission {
            agent: "dev-1".into(),
            command: String::new(),
            reason: "Cleans up".into(),
            tool: "Bash".into(),
            input: serde_json::json!({ "command": "rm -rf target" }),
        };
        let parts = preview(&row).parts;
        assert!(parts.contains(&Part::Code(vec!["rm -rf target".into()])));
        assert!(parts.contains(&Part::Warning(tr("ui.permission.irreversible"))));
        assert!(matches!(&parts[2], Part::Note(n) if n.contains("Cleans up")));
        assert_eq!(
            parts.last(),
            Some(&Part::Note(trn("ui.board.more", 2usize)))
        );
    }

    #[test]
    fn without_a_request_the_sentence_is_said() {
        let mut row = row("t-csv");
        row.decision = None;
        row.tone = Tone::Plain;
        let shown = preview(&row);
        assert_eq!(shown.kind, None);
        assert_eq!(shown.parts[0], Part::Text(row.sentence.clone()));
        row.tone = Tone::Alert;
        assert_eq!(preview(&row).parts[0], Part::Warning(row.sentence.clone()));
    }

    #[test]
    fn every_group_shows_the_links_the_title_and_the_description() {
        let mut row = row("t-csv");
        row.decision = None;
        row.task.own_projects = vec!["api".into(), "front".into()];
        row.task.group_names = vec!["Sites".into()];
        row.task.description = "Why\n\n![capture 1](attachments/capture-1.png)".into();
        for group in Group::ALL {
            row.group = group;
            let shown = preview(&row);
            assert_eq!(shown.heading, tr(group.title_key()));
            let links: Vec<_> = (shown.links.iter())
                .map(|link| {
                    (
                        link.name.as_str(),
                        link.project.as_ref().map(ProjectId::as_str),
                    )
                })
                .collect();
            // A click opens a project; a group has no sheet.
            let project = |name, id| (name, Some(id));
            assert_eq!(
                links,
                [
                    project("<api>", "api"),
                    project("<front>", "front"),
                    ("Sites", None)
                ]
            );
            assert_eq!(shown.title, row.task.title);
            assert_eq!(shown.description.as_deref(), Some("Why"));
        }
        row.task.own_projects.clear();
        row.task.group_names.clear();
        row.task.description = row.task.title.clone();
        let shown = preview(&row);
        assert_eq!(shown.links, [Link::words(tr("ui.board.no_project"))]);
        assert_eq!(shown.description, None);
    }

    #[test]
    fn a_request_replaces_the_brief() {
        let mut row = row("t-csv");
        row.task.description = "a\nb\nc\nd".into();
        assert_eq!(preview(&row).description, None);
        row.decision = None;
        row.group = Group::Moving;
        assert_eq!(preview(&row).description.unwrap(), "a\nb\nc\nd");
    }

    #[test]
    fn a_draft_does_not_say_its_last_line_twice() {
        let mut row = row("t-csv");
        row.decision = None;
        row.more = 0;
        row.group = Group::Later;
        row.task.description = "First\n- Last".into();
        row.sentence = "Last".into();
        assert_eq!(preview(&row).parts, []);
        row.sentence = "After the export".into();
        assert_eq!(preview(&row).parts.len(), 1);
    }

    #[test]
    fn a_finished_task_leads_to_its_summary_else_to_the_last_words() {
        let mut row = row("t-csv");
        row.decision = None;
        row.more = 0;
        assert_eq!(preview(&row).ending, None);
        row.group = Group::Finished;
        row.task.column = KanbanColumn::Done;
        let document = |name: &str| DocumentName {
            version: 1,
            execution: None,
            conclusion: String::new(),
            name: name.into(),
            title: name.into(),
            published_at: None,
            report: None,
        };
        row.task.document_names = ["audit", "z-summary", "summary"].map(document).into();
        let shown = preview(&row);
        assert_eq!(shown.ending, Some(Ending::Document("summary".into())));
        assert_eq!(shown.parts, []);
        // Merged but not closed: finished for the list, still to review for the service.
        row.task.column = KanbanColumn::ToReview;
        row.task.latest_execution = Some("e1".into());
        assert_eq!(preview(&row).ending, shown.ending);
        row.task.document_names.clear();
        row.task.glance.said = None;
        assert_eq!(preview(&row).ending, Some(Ending::Nothing));
    }

    #[test]
    fn what_is_long_is_cut() {
        assert_eq!(cut("a\nb\nc", 2, 10), "a\nb…");
        assert_eq!(cut("abcdef", 2, 3), "abc…");
        assert_eq!(cut(" abc \r\n", 2, 3), "abc");
        let many = ["x"; ITEMS + 1];
        assert_eq!(items(many.into_iter()).last().unwrap(), "…");
        assert_eq!(items(many[1..].iter().copied()).len(), ITEMS);
    }
}
