//! What the human changes on the sheet of a project. What makes an agent push on a site, or starts
//! a recipe that acts outside, is asked about first.

use axum::http::StatusCode;
use honeypot_client::project_sheet::SheetChange;
use honeypot_core::ProjectId;
use honeypot_core::pull_request::PullRules;
use honeypot_core::repeat::{RepeatDraft, RepeatTime};
use honeypot_i18n::trf;
use honeypot_view::project_sheet::rhythm::{Every, read_clock};

use super::new_task::{allowed_runner, runners};
use super::projects::known;
use crate::caller::Pc;
use crate::dto::{EveryKind, ProjectChange, ProjectChangeBody, ProjectChanged, RepeatFields};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

pub(crate) fn change(
    pc: &Pc<'_>,
    id: &ProjectId,
    body: ProjectChangeBody,
) -> Answer<ProjectChanged> {
    known(pc, id)?;
    let what = asked(pc, id, body.change, body.confirmed)?;
    let done = pc.change_sheet(id, what)?;
    Ok(ProjectChanged {
        task: done.task.map(|task| task.to_string()),
        warning: done.launch_error.map(|error| {
            let why = without_folders(&error.message);
            trf("ui.sheet.card.not_started", &[("why", why)])
        }),
    })
}

fn only_with(yes: bool) -> Answer<()> {
    match yes {
        true => Ok(()),
        false => Err(Refusal::conflict("confirmation_required")),
    }
}

fn words(text: &str) -> Answer<String> {
    match text.trim() {
        "" => Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed")),
        text => Ok(text.to_owned()),
    }
}

fn asked(
    pc: &Pc<'_>,
    project: &ProjectId,
    change: ProjectChange,
    confirmed: bool,
) -> Answer<SheetChange> {
    Ok(match change {
        ProjectChange::AddFact { text } => SheetChange::AddFact(words(&text)?),
        ProjectChange::EditFact { id, text } => SheetChange::EditFact {
            id,
            text: words(&text)?,
        },
        ProjectChange::RemoveFact { id } => SheetChange::RemoveFact(id),
        ProjectChange::KeepProposal { id, text } => SheetChange::KeepProposal {
            id,
            text: text.as_deref().map(words).transpose()?,
        },
        ProjectChange::RefuseProposal { id } => SheetChange::RefuseProposal(id),
        ProjectChange::RestoreProposal { id } => SheetChange::RestoreProposal(id),
        ProjectChange::RemoveFile { name } => SheetChange::RemoveFile(name),
        ProjectChange::RefreshPulls => SheetChange::RefreshPulls,
        ProjectChange::SetRules {
            fix_tests,
            fix_remarks,
        } => {
            let now = pc.project_pulls(project)?.rules;
            let more = (fix_tests && !now.fix_tests) || (fix_remarks && !now.fix_remarks);
            only_with(confirmed || !more)?;
            SheetChange::SetPullRules(PullRules {
                fix_tests,
                fix_remarks,
            })
        }
        ProjectChange::Repair { url } => {
            only_with(confirmed)?;
            SheetChange::RepairPull { url }
        }
        ProjectChange::SaveRepeat {
            id,
            fields,
            revision,
        } => {
            let offered = runners(pc.launch_effects(project)?);
            let runner = allowed_runner(offered, &fields.runner, Some(&revision), confirmed)?;
            let kept = match &id {
                Some(id) => criteria(pc, project, id)?,
                None => Vec::new(),
            };
            let draft = draft(fields, runner.id, kept)?;
            match id {
                Some(id) => SheetChange::EditRepeat { id, draft },
                None => SheetChange::AddRepeat(draft),
            }
        }
        ProjectChange::RemoveRepeat { id } => SheetChange::RemoveRepeat(id),
        ProjectChange::PauseRepeat { id, paused } => SheetChange::PauseRepeat { id, paused },
        ProjectChange::StartRepeat { id } => {
            let all = pc.project_repeats(project)?.repeats;
            let one = all.into_iter().find(|view| view.repeat.id == id);
            let runner = one
                .ok_or_else(Refusal::not_found)?
                .repeat
                .draft
                .orchestration;
            let offered = runners(pc.launch_effects(project)?);
            let asks = |r: &crate::dto::RunnerChoice| r.id == runner && r.confirm.is_some();
            only_with(confirmed || !offered.iter().any(asks))?;
            SheetChange::StartRepeat(id)
        }
        ProjectChange::ResumeOnReset { on } => SheetChange::ResumeOnReset(on),
    })
}

/// The phone does not show them: they stay as they were.
fn criteria(pc: &Pc<'_>, project: &ProjectId, id: &str) -> Answer<Vec<String>> {
    let all = pc.project_repeats(project)?.repeats;
    let one = all.into_iter().find(|view| view.repeat.id == id);
    Ok(one
        .ok_or_else(Refusal::not_found)?
        .repeat
        .draft
        .success_criteria)
}

fn draft(fields: RepeatFields, runner: String, criteria: Vec<String>) -> Answer<RepeatDraft> {
    let (hour, minute) = read_clock(&fields.time).ok_or_else(Refusal::bad_request)?;
    let every = match fields.every {
        EveryKind::Day => Every::Day,
        EveryKind::Weekday => Every::Weekday,
        EveryKind::Week => Every::Week,
        EveryKind::Month => Every::Month,
    };
    let time = RepeatTime {
        rhythm: every.rhythm(fields.day, fields.day),
        hour,
        minute,
    };
    if !time.is_valid() {
        return Err(Refusal::bad_request());
    }
    Ok(RepeatDraft {
        title: words(&fields.title)?,
        description: fields.description.trim().to_owned(),
        success_criteria: criteria,
        orchestration: runner,
        time,
    })
}
