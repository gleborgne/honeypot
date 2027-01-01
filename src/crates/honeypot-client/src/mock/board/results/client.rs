//! [`ResultsClient`] of the mock.

use honeypot_core::projection::{
    QuestionCount, ResultDocument, ResultFacts, ResultFailure, ResultTarget, WorkKind,
};
use honeypot_core::{DocumentKind, PointPlace};

use super::super::glance::glance;
use super::*;
use crate::mock::executions::demo_reason;
use crate::mock::{MockClient, OLDER_EXEC};
use crate::results::*;

fn refused(code: &str, message: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: message.into(),
    }
}

fn find<'a>(all: &'a [DocumentDetail], name: &str) -> ClientResult<&'a DocumentDetail> {
    let found = all.iter().find(|d| d.summary.name == name);
    found.ok_or_else(|| ClientError::NotFound(name.to_owned()))
}

/// The version of a document shown today, as one line of its list.
fn current_info(document: &DocumentDetail) -> DocumentVersion {
    let summary = &document.summary;
    let agent = summary.updated_by.actor.agent();
    DocumentVersion {
        version: summary.version,
        at: summary.updated_at,
        by: summary.updated_by.clone(),
        kind: summary.kind,
        title: summary.title.clone(),
        summary: summary.summary.clone(),
        execution: agent.map(|a| a.execution.clone()),
        step: None,
        code: agent.map(|_| AUDIT_CODE.into()),
    }
}

/// The last one first.
fn versions(results: &Results, task: &TaskId, document: &DocumentDetail) -> Vec<DocumentVersion> {
    let name = &document.summary.name;
    let old = results.old.iter().rev();
    let old = old.filter(|v| v.task == *task && v.name == *name);
    let old = old.map(|v| v.info.clone());
    [current_info(document)].into_iter().chain(old).collect()
}

/// What the service answers: the document of the run, and the facts of its glance.
fn result(state: &State, card: &TaskCard, target: &ResultTarget) -> ClientResult<TaskResult> {
    let last_run = card.status.map(|_| exec_id(card.id.as_str()));
    let execution = target.execution.clone().or_else(|| last_run.clone());
    let older = execution.as_ref().is_some_and(|e| e.as_str() == OLDER_EXEC);
    if execution != last_run && !(older && card.id.as_str() == "t-journal") {
        return Err(refused("unknown_execution", "no such execution"));
    }
    let status = match older {
        true => Some(ExecutionStatus::Failed),
        false => card.status,
    };
    let documents = match older {
        true => Vec::new(),
        false => known(state, card),
    };
    // A file published afterwards is not the result.
    let result = documents.iter();
    let main = (result
        .clone()
        .find(|d| d.summary.kind != DocumentKind::Other))
    .or(result.last());
    let shown = match (main, target.version) {
        (Some(main), Some(version)) => {
            let all = versions(&state.board.results, &card.id, main);
            all.into_iter().find(|v| v.version == version)
        }
        (Some(main), None) => Some(current_info(main)),
        (None, _) => None,
    };
    if target.version.is_some() && shown.is_none() {
        return Err(refused("unknown_document_version", "no such version"));
    }
    let failure = execution.as_ref().zip(status).filter(|(_, status)| {
        matches!(
            status,
            ExecutionStatus::Failed | ExecutionStatus::Interrupted
        )
    });
    let failure = failure.map(|(run, status)| ResultFailure {
        step: (status == ExecutionStatus::Failed).then(|| {
            let step = if older { "implementation" } else { "tests" };
            step.into()
        }),
        reason: demo_reason(run, status),
        checkpoint: true,
    });
    let glance = glance(state, card);
    let pictures = main.is_some_and(|d| d.text.contains("!["));
    let work = match shown.as_ref().map(|v| v.kind) {
        _ if failure.is_some() => Some(WorkKind::Failure),
        Some(DocumentKind::Audit) => Some(WorkKind::Audit),
        Some(DocumentKind::Plan) => Some(WorkKind::Plan),
        Some(_) if pictures => Some(WorkKind::Screen),
        // The only file its agent wrote is Markdown.
        Some(_) if card.id.as_str() == "t-docs" => Some(WorkKind::Analysis),
        _ => (glance.files.is_some_and(|f| f.count > 0)).then_some(WorkKind::Correction),
    };
    let asked = documents.iter().flat_map(|d| &d.questions);
    let (answered, open): (Vec<_>, Vec<_>) = asked.partition(|q| q.answer.is_some());
    let finished = status.is_some_and(api::is_final);
    let orphans = state.board.results.orphans.iter();
    let orphans = orphans.filter(|(t, _)| finished && !older && *t == card.id);
    let document = main.zip(shown);
    let author = document.as_ref().map(|(_, v)| v.by.clone());
    let read_version = main.and_then(|d| d.summary.read_version);
    let changes = if card.id.as_str() == BIG_TASK {
        CHANGES_SINCE_AUDIT
    } else {
        0
    };
    Ok(TaskResult {
        facts: ResultFacts {
            target: ResultTarget {
                execution,
                ..target.clone()
            },
            work,
            status,
            stale: document.is_some().then_some(changes),
            document: document.map(|(main, shown)| ResultDocument {
                name: main.summary.name.clone(),
                version: shown.version,
                last_version: main.summary.version,
                kind: shown.kind,
                title: shown.title,
                summary: shown.summary,
                at: shown.at,
                by: shown.by.actor,
                execution: shown.execution,
                code: shown.code,
            }),
            said: glance.said.filter(|_| !older),
            files: glance.files.filter(|_| !older),
            tests: glance.tests.filter(|_| !older),
            points: glance.points,
            questions: QuestionCount {
                open: open.len() as u32,
                answered: answered.len() as u32,
            },
            failure,
            orphans: orphans.map(|(_, path)| path.clone()).collect(),
        },
        author,
        read_version,
    })
}

/// An agent of the task that works, for a message that waits for the end of its turn.
fn works(card: &TaskCard) -> bool {
    matches!(
        card.status,
        Some(
            ExecutionStatus::Running
                | ExecutionStatus::WaitingAnswer
                | ExecutionStatus::WaitingReview
        )
    )
}

/// The words of the human first, then the passage.
impl MockClient {
    fn note(&self, task: &TaskId, document: &str, reaction: &Reaction) -> Made {
        let mut s = self.lock();
        let results = &mut s.board.results;
        let id = format!("note-{}", results.next_note);
        results.next_note += 1;
        let note = PrivateNote {
            id: id.clone(),
            at: Timestamp::now(),
            text: reaction.text.clone().unwrap_or_default(),
            document: document.into(),
            version: reaction.version,
            quote: reaction.quote.clone(),
        };
        results.notes.push((task.clone(), note));
        s.changed();
        Made::Note { id }
    }

    /// The question waits for the end of the turn of the author: it can be taken back.
    fn ask(&self, task: &TaskId, author: Author, reaction: &Reaction) -> ClientResult<Reacted> {
        let to = author.actor.agent().cloned();
        let to = to.ok_or_else(|| refused("nobody_to_write_to", "no agent wrote it"))?;
        let mut s = self.lock();
        let id = format!("demo:{}", s.board.next_entry);
        let words = reaction.text.as_deref().unwrap_or_default();
        let message = ThreadItem::Message {
            from: Actor::Human,
            to: Some(to.clone()),
            text: format!("> {}\n\n{words}", reaction.quote),
            attachments: Vec::new(),
            delivered: false,
            message: Some(id.clone()),
        };
        s.board.push(task, message);
        s.changed();
        Ok(Reacted {
            made: Made::Message { to, id },
            can_undo: true,
            number: None,
            to: Some(author),
        })
    }

    fn point(&self, task: &TaskId, document: &str, reaction: &Reaction) -> ClientResult<Reacted> {
        let review = reaction.kind == ReactionKind::Review;
        let place = PointPlace::Document {
            name: document.into(),
            version: reaction.version,
            section: None,
            excerpt: reaction.quote.clone(),
        };
        let point = NewPoint {
            text: reaction.text.as_ref().unwrap_or(&reaction.quote).clone(),
            review,
            place: Some(place),
        };
        let point = self.new_point(task, &point)?;
        Ok(Reacted {
            made: Made::Point { id: point.id },
            can_undo: true,
            number: Some(point.number as usize),
            to: None,
        })
    }
}

impl MockClient {
    /// The agent that asks comes back, and reads what nobody had.
    pub(crate) fn read_kept_answers(&self, task: &TaskId) {
        let mut s = self.lock();
        let documents = s.board.results.documents.iter_mut();
        for (_, document) in documents.filter(|(of, _)| of == task) {
            let author = document.summary.updated_by.clone();
            let answers = document
                .questions
                .iter_mut()
                .filter_map(|q| q.answer.as_mut());
            for answer in answers.filter(|a| a.state == AnswerState::Kept) {
                answer.state = AnswerState::Delivered;
                answer.to = Some(author.clone());
                answer.can_change = false;
            }
        }
        s.changed();
    }
}

impl ResultsClient for MockClient {
    fn result(&self, target: &ResultTarget) -> ClientResult<TaskResult> {
        let s = self.lock();
        let (card, _) = s.card(&target.task)?;
        result(&s, card, target)
    }

    fn document_at(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<DocumentDetail> {
        let mut document = self.document(task, name)?;
        let tracking = DocumentTracking {
            counts: document.summary.counts,
            items: document.items.clone(),
        };
        if version != document.summary.version {
            let s = self.lock();
            let mut old = s.board.results.old.iter();
            let old = old
                .find(|v| v.task == *task && v.name == name && v.info.version == version)
                .ok_or_else(|| refused("unknown_document_version", "no such version"))?;
            document.text = old.text.clone();
            document.items = old.items.clone();
            document.shown_version = version;
            document.summary.title = old.info.title.clone();
            document.summary.summary = old.info.summary.clone();
            document.summary.kind = old.info.kind;
            document.summary.updated_at = old.info.at;
            document.summary.updated_by = old.info.by.clone();
            document.summary.counts = count(&old.items);
            document.questions.retain(|q| q.version <= version);
        }
        document.tracking = Some(tracking);
        Ok(document)
    }

    fn document_versions(&self, task: &TaskId, name: &str) -> ClientResult<Vec<DocumentVersion>> {
        let document = self.document(task, name)?;
        Ok(versions(&self.lock().board.results, task, &document))
    }

    fn write_document(
        &self,
        task: &TaskId,
        name: &str,
        edit: &DocumentEdit,
    ) -> ClientResult<DocumentDetail> {
        let now = Timestamp::now();
        let mut s = self.lock();
        match document_mut(&mut s, task, name) {
            Ok(document) => {
                if edit.based_on != Some(document.summary.version) {
                    return Err(refused("document_changed", "another version came first"));
                }
                let old = OldVersion {
                    task: task.clone(),
                    name: name.into(),
                    info: current_info(document),
                    text: std::mem::replace(&mut document.text, edit.content.clone()),
                    items: document.items.clone(),
                };
                let summary = &mut document.summary;
                summary.version += 1;
                document.shown_version = summary.version;
                summary.updated_at = now;
                summary.updated_by = Author::default();
                summary.kind = edit.kind.unwrap_or(summary.kind);
                if let Some(title) = &edit.title {
                    summary.title.clone_from(title);
                }
                if let Some(words) = &edit.summary {
                    summary.summary.clone_from(words);
                }
                s.board.results.old.push(old);
            }
            Err(ClientError::NotFound(missing)) if missing == name => {
                let new = read(json!({
                    "name": name, "kind": edit.kind.unwrap_or(DocumentKind::Other),
                    "title": edit.title.as_deref().unwrap_or(name),
                    "summary": edit.summary.clone().unwrap_or_default(),
                    "version": 1, "shown_version": 1, "text": edit.content,
                    "author": { "by": "human" }, "updated_by": { "by": "human" },
                    "created_at": now, "updated_at": now,
                }));
                match task.as_str() {
                    BIG_TASK => s.board.documents.push(new),
                    _ => s.board.results.documents.push((task.clone(), new)),
                }
            }
            Err(error) => return Err(error),
        }
        s.changed();
        drop(s);
        self.document(task, name)
    }

    fn comment_item(
        &self,
        task: &TaskId,
        document: &str,
        item: &str,
        text: &str,
    ) -> ClientResult<Option<Author>> {
        let mut told = None;
        self.change_item(task, document, item, |found| {
            found.log.push(ItemLog {
                at: Timestamp::now(),
                by: Author::default(),
                status: None,
                text: Some(text.into()),
            });
            told = found.agent.clone().filter(|agent| agent.live);
        })?;
        Ok(told)
    }

    fn mark_read(&self, task: &TaskId, name: &str, version: u32) -> ClientResult<()> {
        if version == 0 || self.document(task, name)?.summary.version < version {
            return Err(refused("unknown_document_version", "no such version"));
        }
        let mut s = self.lock();
        s.visit.read_document(task, name, version);
        s.changed();
        Ok(())
    }

    fn task_questions(&self, task: &TaskId) -> ClientResult<Vec<TaskQuestion>> {
        let s = self.lock();
        let (card, _) = s.card(task)?;
        let mut all: Vec<TaskQuestion> = known(&s, card)
            .into_iter()
            .flat_map(|d| {
                let (document, title) = (d.summary.name, d.summary.title);
                d.questions.into_iter().map(move |asked| TaskQuestion {
                    document: document.clone(),
                    title: title.clone(),
                    asked,
                })
            })
            .collect();
        all.sort_by_key(|q| (q.asked.answer.is_some(), q.asked.asked_at));
        Ok(all)
    }

    fn answer_question(
        &self,
        task: &TaskId,
        document: &str,
        question: &str,
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let mut s = self.lock();
        let working = works(s.card(task)?.0);
        let twin = s.asked_too(task, document, question);
        let found = document_mut(&mut s, task, document)?;
        let author = found.summary.updated_by.clone();
        let mut asked = found.questions.iter_mut();
        let asked = asked
            .find(|q| q.question.id == question)
            .ok_or_else(|| refused("unknown_question", "no such question"))?;
        if asked.answer.as_ref().is_some_and(|a| !a.can_change) {
            return Err(refused("answer_delivered", "an agent read the answer"));
        }
        let (option, text) = match reply {
            QuestionReply::Option(id) if asked.question.option(id).is_none() => {
                return Err(refused("invalid_answer", "no such option"));
            }
            QuestionReply::Option(id) => (Some(id.clone()), None),
            QuestionReply::Text(text) => {
                super::asked_twice::check_length(text)?;
                (None, Some(text.clone()))
            }
        };
        let label = |id: &String| asked.question.option(id).map(|o| o.label.clone());
        let words = option.as_ref().and_then(label).or_else(|| text.clone());
        // The agent that waits for it in the conversation has it at once, and the document knows.
        if let (Some(request), Some(words)) = (twin, words) {
            drop(s);
            self.answer(&request, Answer::Reply(words).into())?;
            return self.document(task, document);
        }
        asked.answer = Some(GivenAnswer {
            option,
            text,
            by: Author::default(),
            at: Timestamp::now(),
            state: match working {
                true => AnswerState::Waiting,
                false => AnswerState::Kept,
            },
            to: working.then_some(author),
            can_change: true,
        });
        s.changed();
        drop(s);
        self.document(task, document)
    }

    fn answer_question_seen(
        &self,
        task: &TaskId,
        document: &str,
        (question, mark): (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let known = self.document(task, document)?;
        let mut asked = known.questions.iter();
        let other = asked.any(|q| q.question.id == question && q.mark.as_deref() != mark);
        if mark.is_some() && other {
            return Err(refused("question_changed", "it says something else"));
        }
        self.answer_question(task, document, question, reply)
    }

    fn react(&self, task: &TaskId, document: &str, reaction: &Reaction) -> ClientResult<Reacted> {
        let shown = {
            let s = self.lock();
            let (card, _) = s.card(task)?;
            let all = known(&s, card);
            versions(&s.board.results, task, find(&all, document)?)
        };
        let version = shown.into_iter().find(|v| v.version == reaction.version);
        let version =
            version.ok_or_else(|| refused("unknown_document_version", "no such version"))?;
        let words = reaction.text.as_deref().unwrap_or_default().trim();
        if reaction.quote.trim().is_empty()
            || (reaction.kind == ReactionKind::Ask && words.is_empty())
        {
            return Err(refused("invalid_reaction", "select a passage"));
        }
        match reaction.kind {
            ReactionKind::Note => Ok(Reacted {
                made: self.note(task, document, reaction),
                can_undo: true,
                number: None,
                to: None,
            }),
            ReactionKind::Ask => self.ask(task, version.by, reaction),
            ReactionKind::Review | ReactionKind::Point => self.point(task, document, reaction),
        }
    }

    fn undo_reaction(&self, task: &TaskId, made: &Made) -> ClientResult<()> {
        match made {
            Made::Note { id } => return self.delete_private_note(task, id),
            Made::Message { id, .. } => {
                let mut s = self.lock();
                s.board.threads.retain(|(_, entry)| entry.id != *id);
                s.changed();
            }
            Made::Point { id } => return self.delete_point(task, *id),
        }
        Ok(())
    }

    fn private_notes(&self, task: &TaskId) -> ClientResult<Vec<PrivateNote>> {
        let s = self.lock();
        s.card(task)?;
        let notes = s.board.results.notes.iter().rev();
        let notes = notes.filter(|(t, _)| t == task);
        Ok(notes.map(|(_, note)| note.clone()).collect())
    }

    fn delete_private_note(&self, task: &TaskId, note: &str) -> ClientResult<()> {
        let mut s = self.lock();
        let notes = &mut s.board.results.notes;
        let before = notes.len();
        notes.retain(|(t, n)| t != task || n.id != note);
        if notes.len() == before {
            return Err(ClientError::NotFound(note.into()));
        }
        s.changed();
        Ok(())
    }

    fn remarks(&self, task: &TaskId) -> ClientResult<Vec<Remark>> {
        self.kept_remarks(task)
    }

    fn add_remark(
        &self,
        task: &TaskId,
        document: &str,
        remark: &NewRemark,
    ) -> ClientResult<Remark> {
        self.keep_remark(task, document, remark)
    }

    fn edit_remark(&self, task: &TaskId, remark: &str, text: &str) -> ClientResult<Remark> {
        self.change_remark(task, remark, text)
    }

    fn delete_remark(&self, task: &TaskId, remark: &str) -> ClientResult<()> {
        self.drop_remarks(task, &[remark.to_owned()]).map(drop)
    }

    fn send_remarks(
        &self,
        task: &TaskId,
        document: &str,
        send: &SendRemarks,
    ) -> ClientResult<SentRemarks> {
        self.give_remarks(task, document, send)
    }

    fn orphans(&self, task: &TaskId, execution: Option<&ExecutionId>) -> ClientResult<Vec<String>> {
        let target = ResultTarget {
            task: task.clone(),
            execution: execution.cloned(),
            version: None,
        };
        Ok(self.result(&target)?.facts.orphans)
    }

    fn publish_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<PublishedFile> {
        self.ignore_orphan(task, execution, path)?;
        let file = path.rsplit('/').next().unwrap_or(path);
        let name = file.trim_end_matches(".md");
        let title = name.replace('-', " ");
        let (_, document) = document(
            task.as_str(),
            0,
            json!({ "name": name, "kind": "other", "title": title,
                    "text": format!("# {title}\n\nCopie de `{path}`.\n") }),
        );
        let mut s = self.lock();
        s.board.results.documents.push((task.clone(), document));
        s.changed();
        Ok(PublishedFile {
            name: name.into(),
            version: 1,
        })
    }

    fn ignore_orphan(
        &self,
        task: &TaskId,
        execution: Option<&ExecutionId>,
        path: &str,
    ) -> ClientResult<()> {
        if !self.orphans(task, execution)?.iter().any(|p| p == path) {
            return Err(refused("unknown_orphan", "no such file"));
        }
        let mut s = self.lock();
        let orphans = &mut s.board.results.orphans;
        orphans.retain(|(t, p)| t != task || p != path);
        s.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
