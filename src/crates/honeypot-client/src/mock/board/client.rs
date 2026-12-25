//! [`BoardClient`] of the mock.

use super::*;
use crate::mock::{MockClient, mock_project_name};
use honeypot_core::projection::{TaskPoint, ThreadItem};
use honeypot_core::{Actor, AgentRef, ItemStatus, ProjectId, TaskId};
use jiff::Timestamp;

/// The "waits for another task" badge follows the dependencies.
fn block(card: &mut TaskCard) {
    card.badges.retain(|b| !matches!(b, Badge::BlockedBy(_)));
    if !card.depends_on.is_empty() {
        card.badges.push(Badge::BlockedBy(card.depends_on.len()));
    }
}

/// Where a task with these links works.
fn main_project(state: &crate::mock::State, links: &Links) -> String {
    let scope = links.scope(&state.tree);
    scope
        .first()
        .map_or(api::NO_PROJECT, |p| p.as_str())
        .to_owned()
}

impl BoardClient for MockClient {
    fn add_point(
        &self,
        task: &TaskId,
        text: &str,
        review: bool,
        replaces: Option<u64>,
    ) -> ClientResult<()> {
        let mut s = self.lock();
        s.task_mut(task)?;
        let list = s.points.entry(task.clone()).or_default();
        let edits: usize = list.iter().map(|p| p.item.aliases.len()).sum();
        let last = list.iter().map(|p| p.id).max().unwrap_or_default();
        let id = last + edits as u64 + 1;
        let now = Timestamp::now();
        // As the service does: a new text keeps the id of the point.
        match replaces.and_then(|old| list.iter_mut().find(|p| p.is(old))) {
            Some(point) => point.edit(id, now, text, review),
            None => list.push(TaskPoint::new(id, now, text, review)),
        }
        s.changed();
        Ok(())
    }
    fn review_points(
        &self,
        task: &TaskId,
        request: &RequestId,
        points: &[u64],
        comment: &str,
        words: ReviewWords,
    ) -> ClientResult<()> {
        self.answer(
            request,
            AnswerRequest {
                answer: Answer::RequestChanges,
                comment: Some(comment.into()),
                words,
            },
        )?;
        let mut s = self.lock();
        for p in s.points.entry(task.clone()).or_default() {
            if points.iter().any(|&id| p.is(id)) {
                p.submitted = Some(exec_id(task.as_str()));
            }
        }
        s.changed();
        Ok(())
    }

    fn board(&self) -> ClientResult<Vec<BoardTask>> {
        let s = self.lock();
        Ok(s.tasks
            .iter()
            .map(|card| board_task(&s, card, None))
            .chain(
                s.closed
                    .iter()
                    .map(|(card, at)| board_task(&s, card, Some(*at))),
            )
            .collect())
    }

    fn board_task(&self, task: &TaskId) -> ClientResult<BoardTask> {
        let s = self.lock();
        let (card, closed_at) = s.card(task)?;
        Ok(BoardTask {
            executions: runs(card),
            ..board_task(&s, card, closed_at)
        })
    }

    fn accept_proposal(&self, proposal: &RequestId) -> ClientResult<TaskId> {
        let edits = self
            .inbox()?
            .into_iter()
            .find(|d| &d.id == proposal)
            .and_then(|d| match d.body {
                DecisionBody::TaskProposal {
                    title,
                    description,
                    criteria,
                    ..
                } => Some(ProposalEdits {
                    title,
                    description,
                    criteria,
                }),
                _ => None,
            })
            .ok_or_else(|| ClientError::NotFound(proposal.to_string()))?;
        self.answer(proposal, Answer::AcceptProposal(edits).into())?;
        let s = self.lock();
        Ok(s.tasks.last().expect("the new task").id.clone())
    }

    fn add_task(&self, new: NewTask) -> ClientResult<TaskId> {
        let mut s = self.lock();
        let id = TaskId::from(format!("t-new-{}", s.next_id));
        s.next_id += 1;
        let project = main_project(&s, &new.links);
        let card = crate::mock::task(
            id.as_str(),
            &project,
            &new.title,
            "feature-standard",
            None,
            0,
            None,
            vec![],
        );
        s.details.insert(id.clone(), (new.description, Vec::new()));
        s.board.links.insert(id.clone(), new.links);
        s.tasks.push(card);
        s.changed();
        Ok(id)
    }

    fn change_task(&self, task: &TaskId, change: TaskChange) -> ClientResult<()> {
        let mut s = self.lock();
        if let Some(title) = change.title {
            s.task_mut(task)?.title = title;
        }
        let (description, criteria) = s.details.entry(task.clone()).or_default();
        if let Some(text) = change.description {
            *description = text;
        }
        if let Some(list) = change.criteria {
            *criteria = list;
        }
        s.changed();
        Ok(())
    }

    fn link_task(&self, task: &TaskId, links: Links) -> ClientResult<()> {
        let mut s = self.lock();
        let main = main_project(&s, &links);
        let card = s.task_mut(task)?;
        card.project = ProjectId::from(main.as_str());
        card.project_name = mock_project_name(&main);
        s.board.links.insert(task.clone(), links);
        s.changed();
        Ok(())
    }

    fn schedule_task(&self, task: &TaskId, at: &str, options: LaunchOptions) -> ClientResult<()> {
        let at = api::parse_local_time(at, Timestamp::now())?;
        self.check_launch(task, &options)?;
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.badges.retain(|b| !matches!(b, Badge::Scheduled(_)));
        card.badges.push(Badge::Scheduled(at));
        card.orchestration = options.orchestration;
        s.changed();
        Ok(())
    }

    fn unschedule_task(&self, task: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        s.task_mut(task)?
            .badges
            .retain(|b| !matches!(b, Badge::Scheduled(_)));
        s.changed();
        Ok(())
    }

    fn add_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        if !card.depends_on.contains(on) {
            card.depends_on.push(on.clone());
        }
        block(card);
        s.changed();
        Ok(())
    }

    fn remove_dependency(&self, task: &TaskId, on: &TaskId) -> ClientResult<()> {
        let mut s = self.lock();
        let card = s.task_mut(task)?;
        card.depends_on.retain(|t| t != on);
        block(card);
        s.changed();
        Ok(())
    }

    fn deletion_preview(&self, task: &TaskId) -> ClientResult<DeletionPreview> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let running = card
            .status
            .is_some_and(|st| !api::is_final(st) && st != ExecutionStatus::Interrupted);
        let mut at_risk = Vec::new();
        if card.id.as_str() == BIG_TASK {
            for (branch, commits) in [(LOT_5, 4), (LOT_6, 2)] {
                at_risk.push(WorkAtRisk {
                    repo: "front".into(),
                    kind: RiskKind::UnmergedCommits,
                    target: branch.into(),
                    count: Some(commits),
                });
            }
        }
        if running {
            at_risk.push(WorkAtRisk {
                repo: "front".into(),
                kind: RiskKind::UncommittedFiles,
                target: format!("hp/{}", card.id),
                count: Some(3),
            });
        }
        Ok(DeletionPreview {
            token: format!("demo-{}", at_risk.len()),
            needs_confirmation: running || !at_risk.is_empty(),
            running: if running { runs(card) } else { Vec::new() },
            at_risk,
            pull_requests: Vec::new(),
            files: s.task_files.iter().filter(|(t, _)| t == task).count(),
        })
    }

    fn delete_task(&self, task: &TaskId, _token: &str) -> ClientResult<DeletionReport> {
        let mut s = self.lock();
        s.card(task)?;
        s.tasks.retain(|t| &t.id != task);
        s.closed.retain(|(t, _)| &t.id != task);
        s.decisions.retain(|d| &d.task != task);
        s.changed();
        Ok(DeletionReport::default())
    }

    fn thread(&self, task: &TaskId) -> ClientResult<TaskThread> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        Ok(thread(&s, card))
    }

    fn write_to_task(
        &self,
        task: &TaskId,
        message: OutgoingMessage,
        to: Option<AgentRef>,
    ) -> ClientResult<Written> {
        if let Some(agent) = &to
            && self.hold(&ConversationRef::Agent(agent.clone()), &message)?
        {
            return Ok(Written {
                to,
                answered: None,
                delivery: MessageDelivery::NextTurn,
            });
        }
        let mut s = self.lock();
        let (card, _) = s.card(task)?;
        let to = to.or_else(|| thread(&s, card).recipient);
        let Some(to) = to else {
            return Err(ClientError::Api {
                code: "nobody_to_write_to".into(),
                message: "no agent works on this task".into(),
            });
        };
        // A message reopens a closed task.
        if let Some(at) = s.closed.iter().position(|(card, _)| &card.id == task) {
            let (card, _) = s.closed.remove(at);
            s.tasks.push(card);
        }
        let attachments = message
            .images
            .iter()
            .map(|image| honeypot_core::Attachment {
                id: image.name.clone(),
                media_type: image.media_type.clone(),
                size: image.bytes.len() as u64,
                file: image.name.clone(),
            })
            .collect();
        s.board.push(
            task,
            ThreadItem::Message {
                from: Actor::Human,
                to: Some(to.clone()),
                text: message.text,
                attachments,
                delivered: true,
                message: None,
            },
        );
        s.board.push(
            task,
            ThreadItem::AgentMessage {
                from: to.clone(),
                text: "(réponse simulée de l'agent)".into(),
            },
        );
        s.changed();
        Ok(Written {
            to: Some(to),
            answered: None,
            delivery: MessageDelivery::Immediate,
        })
    }

    fn task_agents(&self, task: &TaskId) -> ClientResult<Vec<RunAgents>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        Ok(runs_of(&s, card))
    }

    fn documents(&self, task: &TaskId) -> ClientResult<Vec<DocumentSummary>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        if task.as_str() != BIG_TASK {
            return Ok(outcome(card).into_iter().map(|d| d.summary).collect());
        }
        Ok(s.board
            .documents
            .iter()
            .map(|d| d.summary.clone())
            .collect())
    }

    fn document(&self, task: &TaskId, name: &str) -> ClientResult<DocumentDetail> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let known = match task.as_str() {
            BIG_TASK => s.board.documents.clone(),
            _ => outcome(card).into_iter().collect(),
        };
        known
            .into_iter()
            .find(|d| d.summary.name == name)
            .ok_or_else(|| ClientError::NotFound(name.to_owned()))
    }

    fn set_item(
        &self,
        _task: &TaskId,
        document: &str,
        item: &str,
        status: ItemStatus,
        note: Option<String>,
    ) -> ClientResult<()> {
        self.change_item(document, item, |found| {
            found.status = status;
            found.log.push(ItemLog {
                at: Timestamp::now(),
                by: Author::default(),
                status: Some(status),
                text: note,
            });
        })
    }

    fn notes(&self, task: &TaskId) -> ClientResult<Vec<TaskNote>> {
        Ok(if task.as_str() == BIG_TASK {
            sample_notes()
        } else {
            Vec::new()
        })
    }
}

impl MockClient {
    fn change_item(
        &self,
        document: &str,
        item: &str,
        change: impl FnOnce(&mut DocumentItem),
    ) -> ClientResult<()> {
        let mut s = self.lock();
        let doc = s
            .board
            .documents
            .iter_mut()
            .find(|d| d.summary.name == document)
            .ok_or_else(|| ClientError::NotFound(document.to_owned()))?;
        let found = doc
            .items
            .iter_mut()
            .find(|i| i.id == item)
            .ok_or_else(|| ClientError::NotFound(item.to_owned()))?;
        change(found);
        doc.summary.counts = count(&doc.items);
        s.changed();
        Ok(())
    }
}
