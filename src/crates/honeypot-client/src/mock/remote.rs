//! The phones of the demo: who answered each request, and what its answers and starts set off.

use std::collections::{BTreeMap, HashMap};

use honeypot_config::SINGLE_AGENT_PREFIX;
use honeypot_core::answered::{
    AnswerEffects, AnsweredBy, AnsweredOutcome, AnsweredRequest, DeviceRef, LaunchEffects,
    OutwardAction,
};
use honeypot_core::models::{HarnessModels, ModelInfo};
use honeypot_core::{ChatId, ExecutionId, ProjectId, RequestId, TaskId};
use jiff::Timestamp;

use super::*;
use crate::board::DocumentDetail;
use crate::board::{BoardClient, Written};
use crate::remote::RemoteClient;
use crate::results::{QuestionReply, ResultsClient, SendAnswers};

/// The demo recipe that pushes before it asks anything: those of its root folder all ask first.
const PUSHING_RECIPE: &str = "adversarial-review";

pub(super) type Answers = HashMap<RequestId, AnsweredRequest>;

/// Notes an answer given on the PC; [`RemoteClient::answer_from`] adds its phone. `run`: none for
/// a chat.
pub(super) fn note(
    answers: &mut Answers,
    request: &RequestId,
    run: Option<&ExecutionId>,
    answer: &Answer,
) {
    let outcome = match answer {
        Answer::Allow(_) | Answer::AllowFolder(..) => AnsweredOutcome::Allowed,
        Answer::Deny => AnsweredOutcome::Denied,
        Answer::Approve => AnsweredOutcome::Approved,
        Answer::RequestChanges => AnsweredOutcome::ChangesRequested,
        _ => AnsweredOutcome::Answered,
    };
    let answered = AnsweredRequest {
        execution: run.cloned(),
        outcome,
        by: AnsweredBy::Pc,
        device: None,
        at: Timestamp::now(),
    };
    answers.insert(request.clone(), answered);
}

impl MockClient {
    /// Somebody edits a recipe, or an agent (`agent:<name>`), on the PC.
    pub fn edit_recipe(&self, name: &str) {
        *(self.lock().recipe_edits.entry(name.to_owned())).or_default() += 1;
    }

    /// The configuration folder of a project disappears; the project stays in the lists.
    pub fn lose_project(&self, project: &ProjectId) {
        self.lock().lost.push(project.clone());
    }

    /// The folders this PC says it has.
    #[must_use]
    pub fn with_folders(self, folders: Vec<String>) -> Self {
        self.lock().folders = folders;
        self
    }

    /// As the service: the linked projects of a task are part of what starts.
    fn task_revision(&self, task: &TaskId, name: &str) -> ClientResult<String> {
        let linked = self.board_task(task)?.projects;
        let own = self.revision_of(name);
        Ok((linked.iter().skip(1)).fold(own, |revision, project| format!("{revision}+{project}")))
    }

    fn revision_of(&self, name: &str) -> String {
        let edits = self.lock().recipe_edits.get(name).copied();
        format!("{name}@{}", edits.unwrap_or_default())
    }

    fn sign(&self, request: &RequestId, device: &DeviceRef) {
        if let Some(answered) = self.lock().answers.get_mut(request) {
            answered.by = AnsweredBy::Phone;
            answered.device = Some(device.clone());
        }
    }
}

impl RemoteClient for MockClient {
    fn answer_from(
        &self,
        device: &DeviceRef,
        request: &RequestId,
        answer: AnswerRequest,
        _images: Vec<crate::ImageAttachment>,
    ) -> ClientResult<()> {
        self.answer(request, answer)?;
        self.sign(request, device);
        Ok(())
    }

    fn harness_models(&self, harness: &str) -> ClientResult<HarnessModels> {
        let model = |id: &str, name: &str, efforts: &[&str]| ModelInfo {
            id: id.into(),
            name: name.into(),
            full_id: None,
            efforts: Some(efforts.iter().map(|e| (*e).to_owned()).collect()),
        };
        let models = match harness {
            "claude" => vec![
                model("opus", "Opus", &["low", "medium", "high", "xhigh", "max"]),
                model("sonnet", "Sonnet", &["low", "medium", "high", "max"]),
                model("haiku", "Haiku", &[]),
            ],
            "codex" => vec![
                model("gpt-5-codex", "GPT-5 Codex", &["low", "medium", "high"]),
                model("gpt-5", "GPT-5", &["minimal", "low", "medium", "high"]),
            ],
            _ => return Err(ClientError::NotFound(harness.to_owned())),
        };
        Ok(HarnessModels {
            default: models.first().cloned(),
            models,
        })
    }

    fn answer_question_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        document: &str,
        asked: (&str, Option<&str>),
        reply: &QuestionReply,
    ) -> ClientResult<DocumentDetail> {
        let twin = self.twin_of(task, document, asked.0);
        let read = self.answer_question_seen(task, document, asked, reply)?;
        if let Some(request) = twin {
            self.sign(&request, device);
        }
        Ok(read)
    }

    fn send_answers_from(
        &self,
        device: &DeviceRef,
        task: &TaskId,
        send: &SendAnswers,
    ) -> ClientResult<()> {
        for given in &send.answers {
            let reply = match (&given.option, &given.text) {
                (Some(option), _) => QuestionReply::Option(option.clone()),
                (None, text) => QuestionReply::Text(text.clone().unwrap_or_default()),
            };
            let asked = (given.question.as_str(), given.mark.as_deref());
            self.answer_question_from(device, task, &given.document, asked, &reply)?;
        }
        self.read_kept_answers(task);
        Ok(())
    }

    fn answer_chat_from(
        &self,
        device: &DeviceRef,
        chat: &ChatId,
        request: &RequestId,
        allow: bool,
    ) -> ClientResult<()> {
        self.answer_chat(chat, request, allow)?;
        let answer = if allow {
            Answer::Allow(PermissionScope::Once)
        } else {
            Answer::Deny
        };
        note(&mut self.lock().answers, request, None, &answer);
        self.sign(request, device);
        Ok(())
    }

    fn answered(&self, request: &RequestId) -> ClientResult<AnsweredRequest> {
        self.lock()
            .answers
            .get(request)
            .cloned()
            .ok_or_else(|| ClientError::NotFound(request.to_string()))
    }

    fn answer_effects(
        &self,
        _execution: &ExecutionId,
        request: &RequestId,
    ) -> ClientResult<AnswerEffects> {
        let next = match request.as_str() {
            "req-diff" => vec![OutwardAction::Push, OutwardAction::PullRequest],
            _ => Vec::new(),
        };
        Ok(AnswerEffects {
            next,
            ..AnswerEffects::default()
        })
    }

    fn pc_folders(&self) -> ClientResult<Vec<String>> {
        Ok(self.lock().folders.clone())
    }

    fn launch_effects(&self, project: &ProjectId) -> ClientResult<BTreeMap<String, LaunchEffects>> {
        if self.lock().lost.contains(project) {
            return Err(ClientError::Api {
                code: "unknown_project".into(),
                message: format!("no project {project} in the root folder"),
            });
        }
        let mut effects = BTreeMap::new();
        let recipes = self.orchestrations_in(Some(project))?;
        for recipe in recipes.into_iter().filter(|recipe| recipe.valid) {
            let Ok(mut actions) = self.before_first_gate(project, &recipe.id) else {
                continue;
            };
            if recipe.id == PUSHING_RECIPE {
                actions.extend([OutwardAction::Push, OutwardAction::PullRequest]);
            }
            let known = LaunchEffects {
                revision: self.revision_of(&recipe.id),
                actions,
                description: recipe.description,
                steps: recipe.steps.len(),
                ..LaunchEffects::default()
            };
            effects.insert(recipe.id, known);
        }
        for agent in self.agents(Some(project))? {
            let name = format!("{SINGLE_AGENT_PREFIX}{}", agent.name);
            let known = LaunchEffects {
                revision: self.revision_of(&name),
                steps: 1,
                harness: serde_json::from_value(agent.harness.into()).ok(),
                model: agent.model,
                ..LaunchEffects::default()
            };
            effects.insert(name, known);
        }
        Ok(effects)
    }

    fn task_launch_effects(&self, task: &TaskId) -> ClientResult<BTreeMap<String, LaunchEffects>> {
        let project = self.board_task(task)?.project().cloned();
        let project = project.ok_or_else(|| ClientError::Api {
            code: "project_required".into(),
            message: "link a project to the task before starting it".into(),
        })?;
        let mut effects = self.launch_effects(&project)?;
        for (name, known) in &mut effects {
            known.revision = self.task_revision(task, name)?;
        }
        Ok(effects)
    }

    fn start_shown(
        &self,
        task: &TaskId,
        options: LaunchOptions,
        revision: &str,
    ) -> ClientResult<ExecutionId> {
        if self.task_revision(task, &options.orchestration)? != revision {
            return Err(ClientError::Api {
                code: "recipe_changed".into(),
                message: "the recipe changed".into(),
            });
        }
        self.start_execution(task, options)
    }

    fn write_to_task_from(
        &self,
        _device: &DeviceRef,
        task: &TaskId,
        message: OutgoingMessage,
    ) -> ClientResult<Written> {
        self.write_to_task(task, message, None)
    }
}
