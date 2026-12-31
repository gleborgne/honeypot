//! A new task: what the form offers, the task itself, and its start.

use std::collections::BTreeMap;

use axum::http::StatusCode;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::board::{BoardTask, NewTask};
use honeypot_client::description::{extension_for, image_link, next_capture_name};
use honeypot_client::{
    ClientError, ClientResult, ImageAttachment, LaunchOptions, LaunchQuestion, Links, WorkMode,
};
use honeypot_config::SINGLE_AGENT_PREFIX;
use honeypot_core::answered::LaunchEffects;
use honeypot_core::{ExecutionId, ProjectId, TaskId};
use honeypot_i18n::{trf, trn};
use honeypot_view::launch_checks::{Gate, gate};
use honeypot_view::task_title::title_of;
use honeypot_view::thread::harness_title;
use jiff::Timestamp;

use super::task::can_start;
use super::{agent_review, effects, labelled};
use crate::caller::Pc;
use crate::dto::{Created, NewTaskBody, NewTaskChoices, ProjectChoice, RunnerChoice, StartBody};
use crate::images;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// By the name to start it with.
type Launches = BTreeMap<String, LaunchEffects>;

pub(crate) fn choices(pc: &Pc<'_>) -> Answer<NewTaskChoices> {
    let projects = pc.projects()?.into_iter().map(|project| {
        Ok(ProjectChoice {
            name: project.label(),
            agent_review: agent_review::at_launch(pc, &project.id),
            runners: offered(pc.launch_effects(&project.id))?,
            id: project.id.to_string(),
        })
    });
    Ok(NewTaskChoices {
        projects: projects.collect::<ClientResult<_>>()?,
    })
}

/// What can start this task: its linked projects count too.
pub(crate) fn runners_of(pc: &Pc<'_>, id: &TaskId) -> Answer<Vec<RunnerChoice>> {
    match pc.board_task(id)?.project() {
        Some(_) => Ok(offered(pc.task_launch_effects(id))?),
        None => Ok(Vec::new()),
    }
}

/// Nothing runs in a project whose folder is gone; the others keep their runners.
fn offered(known: ClientResult<Launches>) -> ClientResult<Vec<RunnerChoice>> {
    match known {
        Err(ClientError::Api { code, .. }) if code == "unknown_project" => Ok(Vec::new()),
        known => known.map(runners),
    }
}

/// The recipes, then the agents. All that is said of one comes from the same reading of the
/// configuration as its revision.
pub(super) fn runners(known: Launches) -> Vec<RunnerChoice> {
    let (agents, recipes): (Vec<_>, Vec<_>) = known
        .into_iter()
        .partition(|(id, _)| id.starts_with(SINGLE_AGENT_PREFIX));
    let all = recipes.into_iter().chain(agents);
    all.map(|(id, known)| RunnerChoice {
        confirm: effects::confirm(&known.actions, "mobile_gateway.confirm.start"),
        name: id.strip_prefix(SINGLE_AGENT_PREFIX).unwrap_or(&id).into(),
        description: match &known.harness {
            Some(harness) => {
                let harness = harness_title(&harness.to_string());
                let model = known.model.iter().cloned();
                let words: Vec<_> = [harness].into_iter().chain(model).collect();
                words.join(" · ")
            }
            None => {
                let steps = trn("ui.pick.steps", known.steps);
                match known.description.trim() {
                    "" => steps,
                    text => format!("{steps} · {text}"),
                }
            }
        },
        revision: known.revision,
        id,
    })
    .collect()
}

pub(crate) fn create(pc: &Pc<'_>, body: NewTaskBody) -> Answer<Created> {
    // All that can be refused is refused before the task exists.
    let images = images::read(body.images)?;
    let text = body.text.trim();
    let title = title_of(text);
    if title.is_empty() {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed"));
    }
    if (body.ticket.as_deref()).is_some_and(|link| !super::tickets::may_be_kept(link)) {
        return Err(Refusal::bad_request());
    }
    let project = match &body.project {
        Some(wanted) => {
            let known = pc.projects()?.into_iter().find(|p| p.id.as_str() == wanted);
            Some(known.ok_or_else(Refusal::not_found)?.id)
        }
        None => None,
    };
    let start = match &body.start {
        Some(runner) => {
            let project = project.as_ref().ok_or_else(Refusal::bad_request)?;
            let shown = body.revision.as_deref();
            let offered = runners(pc.launch_effects(project)?);
            Some(allowed_runner(offered, runner, shown, body.confirmed)?)
        }
        None => None,
    };
    let task = pc.add_task(NewTask {
        title,
        description: text.to_owned(),
        links: Links::from(project.iter().cloned().collect::<Vec<_>>()),
        ticket_url: body.ticket,
    })?;
    // From here on the task exists: what fails is a warning, not a refusal, unless the whole call
    // broke off.
    let failed = match attach(pc, project.as_ref(), &task, text, images) {
        Err(refusal) => Some(("mobile_gateway.new_task.images_lost", refusal)),
        Ok(()) => match (&start, &project) {
            (Some(runner), Some(project)) => {
                let options = LaunchOptions {
                    agent_review: body.agent_review,
                    ..LaunchOptions::default()
                };
                launch(pc, &task, project, runner, options)
                    .err()
                    .map(|refusal| ("mobile_gateway.new_task.not_started", refusal))
            }
            _ => None,
        },
    };
    let warning = match failed {
        Some((_, refusal)) if refusal.breaks_the_call() => return Err(refusal),
        Some((key, refusal)) => {
            let why = without_folders(&refusal.text());
            Some(trf(key, &[("why", why)]))
        }
        None => None,
    };
    Ok(Created {
        id: task.to_string(),
        warning,
    })
}

/// Puts the pictures next to the task, and their links at the end of its description.
fn attach(
    pc: &Pc<'_>,
    project: Option<&ProjectId>,
    task: &TaskId,
    text: &str,
    images: Vec<ImageAttachment>,
) -> Answer<()> {
    if images.is_empty() {
        return Ok(());
    }
    let project = project.cloned().unwrap_or_else(|| NO_PROJECT.into());
    let mut description = text.to_owned();
    let mut stored: Vec<String> = Vec::new();
    let mut done = Ok(());
    for image in images {
        let ext = extension_for(&image.media_type).unwrap_or("png");
        let name = next_capture_name(stored.iter().map(String::as_str), ext);
        match pc.upload_task_attachment(&project, task, &name, &image.media_type, image.bytes) {
            Ok(uploaded) => {
                description.push_str(&format!("\n\n{}", image_link(&uploaded.file)));
                stored.push(uploaded.file);
            }
            Err(error) => {
                done = Err(error.into());
                break;
            }
        }
    }
    if !stored.is_empty() {
        pc.set_task_description(&project, task, &description)?;
    }
    done
}

pub(crate) fn start(pc: &Pc<'_>, id: &TaskId, body: &StartBody) -> Answer<()> {
    let runner = &body.runner;
    let task = pc.board_task(id)?;
    let status = pc.run(id)?.map(|run| run.status);
    if !can_start(&task, status) {
        return Err(Refusal::conflict("state_changed"));
    }
    let shown = Shown {
        runner,
        project: body.project.as_deref(),
        revision: body.revision.as_deref(),
        confirmed: body.confirmed,
    };
    let (project, runner) = shown.still(pc, &task)?;
    let options = LaunchOptions {
        points: body.points.clone(),
        agent_review: body.agent_review,
        ..LaunchOptions::default()
    };
    launch(pc, id, &project, &runner, options)?;
    Ok(())
}

/// What the human saw when they chose who works on a task.
pub(super) struct Shown<'a> {
    pub runner: &'a str,
    pub project: Option<&'a str>,
    pub revision: Option<&'a str>,
    pub confirmed: bool,
}

impl Shown<'_> {
    /// The project and the runner, when they are still those.
    pub fn still(&self, pc: &Pc<'_>, task: &BoardTask) -> Answer<(ProjectId, RunnerChoice)> {
        let project = task.project().ok_or_else(Refusal::bad_request)?;
        // The task and its runners are read apart: the runners of another project may have been on
        // screen under the name of the old one.
        if self.project != Some(project.as_str()) {
            return Err(Refusal::conflict("recipe_changed"));
        }
        let offered = runners(pc.task_launch_effects(&task.id)?);
        let runner = allowed_runner(offered, self.runner, self.revision, self.confirmed)?;
        Ok((project.clone(), runner))
    }
}

/// Only what the form offers, as it was shown, and only with the yes of the human when it sends
/// something outside before it asks them again.
pub(super) fn allowed_runner(
    offered: Vec<RunnerChoice>,
    runner: &str,
    shown: Option<&str>,
    confirmed: bool,
) -> Answer<RunnerChoice> {
    let known = offered.into_iter().find(|r| r.id == runner);
    let known = known.ok_or_else(Refusal::bad_request)?;
    if shown != Some(known.revision.as_str()) {
        return Err(Refusal::conflict("recipe_changed"));
    }
    if known.confirm.is_some() && !confirmed {
        return Err(Refusal::conflict("confirmation_required"));
    }
    Ok(known)
}

/// The service compares the revision again with what it really starts: the recipe may change
/// until then.
pub(super) fn launch(
    pc: &Pc<'_>,
    task: &TaskId,
    project: &ProjectId,
    runner: &RunnerChoice,
    options: LaunchOptions,
) -> Answer<ExecutionId> {
    let options = checked(pc, task, project, runner, options)?;
    Ok(pc.start_shown(task, options, &runner.revision)?)
}

/// The same start, later. The recipe that starts then is the one of that day, as on the PC.
pub(super) fn plan_launch(
    pc: &Pc<'_>,
    task: &TaskId,
    project: &ProjectId,
    runner: &RunnerChoice,
    options: LaunchOptions,
    at: Timestamp,
) -> Answer<()> {
    let options = checked(pc, task, project, runner, options)?;
    Ok(pc.schedule_task(task, &at.to_string(), options)?)
}

/// Refuses what could not go to its end.
fn checked(
    pc: &Pc<'_>,
    task: &TaskId,
    project: &ProjectId,
    runner: &RunnerChoice,
    options: LaunchOptions,
) -> Answer<LaunchOptions> {
    let projects = match pc.board_task(task) {
        Ok(task) if !task.projects.is_empty() => task.projects,
        _ => vec![project.clone()],
    };
    let preview = pc.launch_preview(&LaunchQuestion {
        harness: None,
        projects,
        orchestration: runner.id.clone(),
        mode: WorkMode::default(),
        repos: Vec::new(),
    })?;
    // To stop before the step that cannot succeed is a choice made in front of the PC.
    if let Gate::Closed(_) = gate(&preview, None) {
        let why = (preview.problems.iter())
            .map(|problem| labelled(&problem.step, &problem.reason()))
            .collect::<Vec<_>>()
            .join("\n");
        return Err(Refusal::said(StatusCode::CONFLICT, "cannot_start", why));
    }
    Ok(LaunchOptions {
        orchestration: runner.id.clone(),
        ..options
    })
}
