//! A new task: what the form offers, the task itself, and its start.

use axum::http::StatusCode;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::board::NewTask;
use honeypot_client::description::{extension_for, image_link, next_capture_name};
use honeypot_client::{
    ClientResult, ImageAttachment, LaunchOptions, LaunchQuestion, Links, WorkMode,
};
use honeypot_config::SINGLE_AGENT_PREFIX;
use honeypot_core::{ProjectId, TaskId};
use honeypot_i18n::{trf, trn};
use honeypot_view::launch_checks::{Gate, gate};
use honeypot_view::task_title::title_of;
use honeypot_view::thread::harness_title;

use super::task::can_start;
use super::{effects, labelled};
use crate::caller::Pc;
use crate::dto::{Created, NewTaskBody, NewTaskChoices, ProjectChoice, RunnerChoice, StartBody};
use crate::images;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

pub(crate) fn choices(pc: &Pc<'_>) -> Answer<NewTaskChoices> {
    let projects = pc.projects()?.into_iter().map(|project| {
        Ok(ProjectChoice {
            name: project.label(),
            runners: runners(pc, &project.id)?,
            id: project.id.to_string(),
        })
    });
    Ok(NewTaskChoices {
        projects: projects.collect::<ClientResult<_>>()?,
    })
}

/// The recipes then the agents of a project: the default one of the PC comes first.
fn runners(pc: &Pc<'_>, project: &ProjectId) -> ClientResult<Vec<RunnerChoice>> {
    let recipes = pc.orchestrations_in(Some(project))?.into_iter();
    // What the PC cannot read is not offered: it could not start.
    let launch = pc.launch_effects(project)?;
    let recipes = recipes.filter(|recipe| recipe.valid).filter_map(|recipe| {
        let steps = trn("ui.pick.steps", recipe.steps.len());
        let known = launch.get(&recipe.id)?;
        Some(RunnerChoice {
            confirm: effects::confirm(&known.actions, "mobile_gateway.confirm.start"),
            revision: known.revision.clone(),
            name: recipe.id.clone(),
            description: match recipe.description.trim() {
                "" => steps,
                text => format!("{steps} · {text}"),
            },
            id: recipe.id,
        })
    });
    let agents = pc.agents(Some(project))?.into_iter().filter_map(|agent| {
        let harness = harness_title(&agent.harness);
        let id = format!("{SINGLE_AGENT_PREFIX}{}", agent.name);
        let known = launch.get(&id)?;
        Some(RunnerChoice {
            confirm: effects::confirm(&known.actions, "mobile_gateway.confirm.start"),
            revision: known.revision.clone(),
            id,
            description: match &agent.model {
                Some(model) => format!("{harness} · {model}"),
                None => harness,
            },
            name: agent.name,
        })
    });
    Ok(recipes.chain(agents).collect())
}

pub(crate) fn create(pc: &Pc<'_>, body: NewTaskBody) -> Answer<Created> {
    // All that can be refused is refused before the task exists.
    let images = images::read(body.images)?;
    let text = body.text.trim();
    let title = title_of(text);
    if title.is_empty() {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed"));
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
            Some(allowed_runner(pc, project, runner, shown, body.confirmed)?)
        }
        None => None,
    };
    let task = pc.add_task(NewTask {
        title,
        description: text.to_owned(),
        links: Links::from(project.iter().cloned().collect::<Vec<_>>()),
    })?;
    // From here on the task exists: what fails is a warning, not a refusal.
    let warning = match attach(pc, project.as_ref(), &task, text, images) {
        Err(why) => Some(("mobile_gateway.new_task.images_lost", why)),
        Ok(()) => match (&start, &project) {
            (Some(runner), Some(project)) => launch(pc, &task, project, runner)
                .err()
                .map(|refusal| ("mobile_gateway.new_task.not_started", refusal.text())),
            _ => None,
        },
    };
    Ok(Created {
        id: task.to_string(),
        warning: warning.map(|(key, why)| trf(key, &[("why", without_folders(&why))])),
    })
}

/// Puts the pictures next to the task, and their links at the end of its description.
fn attach(
    pc: &Pc<'_>,
    project: Option<&ProjectId>,
    task: &TaskId,
    text: &str,
    images: Vec<ImageAttachment>,
) -> Result<(), String> {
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
                done = Err(error.to_string());
                break;
            }
        }
    }
    if !stored.is_empty() {
        pc.set_task_description(&project, task, &description)
            .map_err(|error| error.to_string())?;
    }
    done
}

pub(crate) fn start(pc: &Pc<'_>, id: &TaskId, body: &StartBody) -> Answer<()> {
    let runner = &body.runner;
    let task = pc.board_task(id)?;
    let status = pc.execution(id)?.map(|run| run.status);
    if !can_start(&task, status) {
        return Err(Refusal::conflict("state_changed"));
    }
    let project = task.project().ok_or_else(Refusal::bad_request)?;
    let runner = allowed_runner(
        pc,
        project,
        runner,
        body.revision.as_deref(),
        body.confirmed,
    )?;
    launch(pc, id, project, &runner)
}

/// Only what the form offers, as it was shown, and only with the yes of the human when it sends
/// something outside before it asks them again.
fn allowed_runner(
    pc: &Pc<'_>,
    project: &ProjectId,
    runner: &str,
    shown: Option<&str>,
    confirmed: bool,
) -> Answer<RunnerChoice> {
    let known = runners(pc, project)?.into_iter().find(|r| r.id == runner);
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
fn launch(pc: &Pc<'_>, task: &TaskId, project: &ProjectId, runner: &RunnerChoice) -> Answer<()> {
    let projects = match pc.board_task(task) {
        Ok(task) if !task.projects.is_empty() => task.projects,
        _ => vec![project.clone()],
    };
    let preview = pc.launch_preview(&LaunchQuestion {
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
    let options = LaunchOptions {
        orchestration: runner.id.clone(),
        ..LaunchOptions::default()
    };
    pc.start_shown(task, options, &runner.revision)?;
    Ok(())
}
