//! A conversation with one more agent of a task: the words of the human start it.

use honeypot_client::LaunchOptions;
use honeypot_client::beside::{first_agent, with_pictures};
use honeypot_config::single_agent;
use honeypot_core::TaskId;

use super::new_task::{Shown, launch};
use super::task::can_add_agent;
use crate::caller::Pc;
use crate::dto::{AgentPlace, NewAgentBody, NewAgentView};
use crate::images;
use crate::refusal::{Answer, Refusal};

pub(crate) fn open(pc: &Pc<'_>, id: &TaskId, body: NewAgentBody) -> Answer<NewAgentView> {
    let images = images::read(body.images)?;
    let empty = body.text.trim().is_empty() && images.is_empty();
    if empty || single_agent(&body.runner).is_none() {
        return Err(Refusal::bad_request());
    }
    let task = pc.board_task(id)?;
    if !can_add_agent(&task) {
        return Err(Refusal::conflict("state_changed"));
    }
    let shown = Shown {
        runner: &body.runner,
        project: body.project.as_deref(),
        revision: body.revision.as_deref(),
        confirmed: body.confirmed,
    };
    let (project, runner) = shown.still(pc, &task)?;
    let words = with_pictures(&body.text, images, |name, kind, bytes| {
        pc.upload_task_attachment(&project, id, name, kind, bytes)
    })?;
    let options = LaunchOptions {
        chat: Some(words),
        ..LaunchOptions::default()
    };
    let run = launch(pc, id, &project, &runner, options)?;
    let agent = first_agent(&run, || pc.task_agents(id));
    Ok(NewAgentView {
        place: agent.map(|agent| AgentPlace {
            execution: agent.execution.to_string(),
            agent: agent.agent,
        }),
    })
}
