//! The review of a task by an agent: the line of its task, its screen, and what the human decides
//! of it. Every word and every right is `honeypot_view::agent_review`.

use axum::http::StatusCode;
use honeypot_client::board::BoardTask;
use honeypot_client::{
    ClientError, Decision, DiffData, DiffFile, RemarkAction, ReviewOffer, ReviewStart,
};
use honeypot_core::agent_review::{
    AgentReview, MAX_READERS, RemarkPlace, RemarkSeverity, ReviewScope,
};
use honeypot_core::answered::OutwardAction;
use honeypot_core::roles::RoleModel;
use honeypot_core::{ProjectId, RequestId, TaskId};
use honeypot_i18n::tr;
use honeypot_view::agent_review::{
    self as model, Ask, AskForm, Opinion, RemarkRow, RemarkTarget, ReviewPane, Ticks,
};
use honeypot_view::review_places::{Lost, file_path, named_file};

use super::effects;
use super::logbook::or_nothing;
use super::task::{DIFF_LINES, cut_diff};
use super::waiting_code::WaitingCode;
use crate::caller::Pc;
use crate::dto::*;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal, is_code};

/// What the words of a review are made from, read once.
struct Read {
    task: BoardTask,
    gate: Option<Decision>,
    /// `None` too when nothing waits for the human: there is nothing to have reviewed.
    offer: Option<ReviewOffer>,
}

impl Read {
    fn of(pc: &Pc<'_>, id: &TaskId) -> Answer<Self> {
        let task = pc.board_task(id)?;
        let inbox = pc.inbox()?;
        let offer = offer_of(pc, &task, &inbox)?;
        let gate = gate_of(&task, &inbox, offer.as_ref()).cloned();
        Ok(Self { task, gate, offer })
    }

    fn gate(&self) -> Option<&RequestId> {
        self.gate.as_ref().map(|gate| &gate.id)
    }

    fn button(&self) -> Option<model::AskButton> {
        model::ask_button(&self.task, self.offer.as_ref(), self.gate())
    }

    fn pane(&self, pc: &Pc<'_>) -> Option<ReviewPane> {
        let files = self.offer.as_ref().map(|offer| &offer.files);
        model::review_pane(&self.task, self.gate(), files, None, pc.now)
    }

    fn review(&self) -> Option<&AgentReview> {
        self.task.agent_review.as_deref()
    }

    /// What to ask before remarks are sent to be fixed. Without a gate that sends them back, a
    /// run may start, and nobody knows what it sets off.
    fn confirm_fix(&self, pc: &Pc<'_>) -> Answer<Option<Confirm>> {
        const YES: &str = "mobile_gateway.confirm.changes";
        let unknown = || effects::confirm(&[OutwardAction::Unknown], YES);
        // The remarks go to the run that was read: another gate says nothing of it.
        let is_read = |gate: &&Decision| {
            (self.review()).is_some_and(|review| {
                review.reviewed == gate.execution && review.request.as_ref() == Some(&gate.id)
            })
        };
        let Some(gate) = self.gate.as_ref().filter(is_read) else {
            return Ok(unknown());
        };
        let effects = effects::of(pc, gate);
        if effects.reject_ends {
            return Ok(unknown());
        }
        let code = WaitingCode::of(pc, gate)?;
        Ok(code.confirm_changes(effects::confirm(&effects.rejected, YES)))
    }

    /// How the review ended, for a phone that still showed it running, or not asked.
    fn already(&self, pc: &Pc<'_>) -> Refusal {
        let entry = model::review_entry(&self.task, self.offer.as_ref(), self.gate(), pc.now);
        let said = entry.and_then(|entry| entry.running.or(entry.failed).or(entry.opinion));
        Refusal::already_answered(said.unwrap_or_else(already_done))
    }
}

/// "Somebody answered already."
pub(super) fn already_done() -> String {
    tr("mobile_gateway.answered.already")
}

/// The review by the human that goes with the one of the agent.
fn gate_of<'a>(
    task: &BoardTask,
    inbox: &'a [Decision],
    offer: Option<&ReviewOffer>,
) -> Option<&'a Decision> {
    let id = model::gate_reviewed(task, inbox, offer)?;
    inbox.iter().find(|decision| &decision.id == id)
}

/// Asked only when it can serve: the service reads the changes to answer.
fn offer_of(pc: &Pc<'_>, task: &BoardTask, inbox: &[Decision]) -> Answer<Option<ReviewOffer>> {
    match model::gate(task, inbox.iter()).is_some() {
        true => or_nothing(pc.review_offer(&task.id)),
        false => Ok(None),
    }
}

/// Whether [`entry`] is worth asking for: known without git.
pub(super) fn may_have_entry(task: &BoardTask, inbox: &[Decision]) -> bool {
    task.agent_review.is_some() || model::gate(task, inbox.iter()).is_some()
}

/// The line of the review on the page of its task. Apart from the task: git may take seconds to
/// count the files of every repository, and the rest does not wait.
pub(crate) fn entry(pc: &Pc<'_>, id: &TaskId) -> Answer<Option<ReviewEntryView>> {
    let (task, inbox) = (&pc.board_task(id)?, &pc.inbox()?);
    let offer = offer_of(pc, task, inbox)?;
    let gate = gate_of(task, inbox, offer.as_ref()).map(|gate| &gate.id);
    let Some(entry) = model::review_entry(task, offer.as_ref(), gate, pc.now) else {
        return Ok(None);
    };
    let review = task.agent_review.as_deref();
    Ok(Some(ReviewEntryView {
        running: entry
            .running
            .zip(review)
            .map(|(text, review)| bar(review, text)),
        failed: entry.failed.map(|text| without_folders(&text)),
        opinion: entry.opinion,
        ask: entry.ask.map(ask_view),
    }))
}

fn bar(review: &AgentReview, text: String) -> ReviewRunningView {
    ReviewRunningView {
        review: review.execution.to_string(),
        text,
        stop: model::stop_label(),
    }
}

fn ask_view(button: model::AskButton) -> ReviewAskView {
    ReviewAskView {
        label: button.label,
        again: button.again.as_ref().map(|again| scope_view(again.scope)),
        readers: (button.again.iter())
            .flat_map(|again| again.readers.iter().map(model_id))
            .collect(),
        problem: button.problem,
    }
}

fn scope_view(scope: ReviewScope) -> ReviewScopeView {
    match scope {
        ReviewScope::All => ReviewScopeView::All,
        ReviewScope::LastBatch => ReviewScopeView::LastBatch,
    }
}

fn scope_of(scope: ReviewScopeView) -> ReviewScope {
    match scope {
        ReviewScopeView::All => ReviewScope::All,
        ReviewScopeView::LastBatch => ReviewScope::LastBatch,
    }
}

/// Only compared with those the server offers, never read back.
fn model_id(model: &RoleModel) -> String {
    let part = |part: &Option<String>| part.clone().unwrap_or_default();
    format!(
        "{}|{}|{}",
        model.harness,
        part(&model.model),
        part(&model.effort)
    )
}

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<AgentReviewView> {
    let read = Read::of(pc, id)?;
    let button = read.button();
    let mut view = AgentReviewView {
        task: id.to_string(),
        title: read.task.title.clone(),
        form: (button.as_ref())
            .filter(|button| button.again.is_none())
            .and_then(|button| Some(form(&read, button, read.offer.as_ref()?))),
        running: None,
        failed: None,
        ask: button.map(ask_view),
        opinion: None,
        request: read.gate().map(ToString::to_string),
    };
    let Some(review) = read.review() else {
        return Ok(view);
    };
    match read.pane(pc) {
        Some(ReviewPane::Running(running)) => {
            let text = model::running_bar(&read.task, pc.now).unwrap_or(running.title);
            view.running = Some(ReviewReadingView {
                bar: bar(review, text),
                text: running.text,
                readers: running.readers,
                fallback: running.fallback,
            });
        }
        Some(ReviewPane::Failed) => {
            view.failed = model::failed(&read.task).map(|text| without_folders(&text));
        }
        Some(ReviewPane::Opinion(said)) => {
            view.opinion = Some(opinion(pc, &read, review, *said)?);
        }
        None => {}
    }
    Ok(view)
}

fn form(read: &Read, button: &model::AskButton, offer: &ReviewOffer) -> ReviewFormView {
    let asked = |model: Option<RoleModel>| -> Ask {
        let form = AskForm {
            readers: model.into_iter().collect(),
            ..AskForm::default()
        };
        model::ask(&read.task, offer, &form)
    };
    let first = asked(None);
    let models = first.models.iter().map(|choice| {
        let with = asked(Some(choice.model.clone()));
        ReviewModelView {
            id: model_id(&choice.model),
            name: choice.name.clone(),
            note: choice.note.clone(),
            chosen: choice.chosen,
            cost: with.cost,
            fallback: with.fallback,
            problem: with.problem,
        }
    });
    ReviewFormView {
        models: models.collect(),
        lead: first.lead,
        model_label: first.model_label,
        scope_label: first.scope_label,
        scopes: (first.scopes.into_iter())
            .map(|scope| ReviewScopeChoice {
                scope: scope_view(scope.scope),
                title: scope.title,
                detail: scope.detail,
                chosen: scope.chosen,
            })
            .collect(),
        problem: button.problem.clone().or(first.problem),
        start: first.start,
        most: MAX_READERS,
        instructions_label: first.instructions_label,
        instructions_hint: first.instructions_hint,
    }
}

fn opinion(
    pc: &Pc<'_>,
    read: &Read,
    review: &AgentReview,
    said: Opinion,
) -> Answer<ReviewOpinionView> {
    let decide = match (model::tick_words(&read.task, review), said.actions) {
        (Some(words), Some(actions)) => Some(DecideView {
            fix: words.fix,
            confirm: read.confirm_fix(pc)?,
            keep: actions.keep,
            dismiss: actions.dismiss,
            dismiss_titles: words.dismiss,
            why: model::dismiss_form(&Ticks::of(review, None)).placeholder,
            hints: words.hints,
            stays: (words.stays.into_iter())
                .map(|(remark, text)| RemarkStays { remark, text })
                .collect(),
        }),
        _ => None,
    };
    Ok(ReviewOpinionView {
        review: review.execution.to_string(),
        by: said.by,
        time: model::review_time(review, pc.now),
        before: said.before,
        fallback: said.fallback,
        summary: summary(said.summary, &said.failed).map(|text| without_folders(&text)),
        remarks: said.remarks.into_iter().map(remark_view).collect(),
        decide,
    })
}

/// The summary, then a line for each criterion that is not met: the screen writes it as Markdown.
fn summary(said: Option<String>, failed: &[model::FailedCriterion]) -> Option<String> {
    let line = |one: &model::FailedCriterion| {
        let why = one.note.as_ref().map(|note| format!(" {}", note.trim()));
        let why = why.unwrap_or_default().replace('\n', " ");
        format!(
            "- {}. {}.{why}",
            one.text.trim().trim_end_matches('.'),
            one.said
        )
    };
    let lines: Vec<String> = failed.iter().map(line).collect();
    let lines = (!lines.is_empty()).then(|| lines.join("\n"));
    let parts: Vec<String> = said.into_iter().chain(lines).collect();
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

fn remark_view(row: RemarkRow) -> RemarkView {
    let opens =
        (row.link.as_ref()).is_some_and(|link| matches!(link.opens, RemarkTarget::Code { .. }));
    RemarkView {
        id: row.id,
        title: without_folders(&row.title),
        by: row.by,
        text: row.text.map(|text| without_folders(&text)),
        severity: match row.severity {
            RemarkSeverity::Grave => SeverityView::Grave,
            RemarkSeverity::Medium => SeverityView::Medium,
            RemarkSeverity::Light => SeverityView::Light,
        },
        severity_word: row.severity_word,
        place: row.link.map(|link| without_folders(&link.text)),
        opens,
        unplaced: row.unplaced,
        ticked: row.ticked,
        became: row.became.map(|became| RemarkBecame {
            text: without_folders(&became.text),
            point: became.point,
        }),
        label: without_folders(&row.label),
    }
}

/// The code a remark is about. The phone names the remark, never a file: the place is the one the
/// reviewer gave, and only the changes of the run it read are looked at.
pub(crate) fn code(pc: &Pc<'_>, id: &TaskId, remark: &str) -> Answer<RemarkCodeView> {
    let task = pc.board_task(id)?;
    let known = task.agent_review.as_deref().and_then(|review| {
        let number = remark.parse().ok()?;
        Some((review, review.remark(number)?))
    });
    let (review, remark) = known.ok_or_else(Refusal::not_found)?;
    let place = remark.place.as_ref().ok_or_else(Refusal::not_found)?;
    let row = remark_row(&task, review, remark.id);
    let lost = |why| {
        let text = model::place_lost(why, &without_folders(&place.path));
        Refusal::said(StatusCode::CONFLICT, "place_gone", text)
    };
    let changes = pc.diff(&review.reviewed)?;
    let name = named_file(&changes, place.repo.as_deref(), &place.path).map_err(lost)?;
    let file = (changes.files.into_iter()).find(|file| file_path(file) == name);
    let file = file.ok_or_else(|| lost(Lost::Gone))?;
    let (file, at, cut) = around(file, place);
    let mut diff = cut_diff(DiffData { files: vec![file] }, DIFF_LINES);
    diff.cut |= cut;
    Ok(RemarkCodeView {
        title: without_folders(&remark.title),
        place: row.unwrap_or_else(|| without_folders(&place.path)),
        diff,
        at,
    })
}

/// "src/search.ts, line 31", as on the screen of the review.
fn remark_row(task: &BoardTask, review: &AgentReview, remark: u32) -> Option<String> {
    let opinion = model::opinion(task, review, None, &Ticks::of(review, None));
    let row = opinion.remarks.into_iter().find(|row| row.id == remark)?;
    row.link.map(|link| without_folders(&link.text))
}

/// The file, where the place starts in it, and whether its beginning was left out: a file too
/// long for a phone is cut around the place, not after its first lines.
fn around(mut file: DiffFile, place: &RemarkPlace) -> (DiffFile, Option<u32>, bool) {
    let start = place.lines.map(|lines| lines.start);
    let at = start.and_then(|start| {
        let here = |line: &honeypot_client::DiffLine| line.new_no.is_some_and(|n| n >= start);
        file.lines.iter().position(here)
    });
    let Some(at) = at else {
        return (file, None, false);
    };
    let left_out = match at < DIFF_LINES / 2 {
        true => 0,
        false => at - DIFF_LINES / 2,
    };
    file.lines.drain(..left_out);
    (file, u32::try_from(at - left_out).ok(), left_out > 0)
}

pub(crate) fn start(pc: &Pc<'_>, id: &TaskId, body: StartReviewBody) -> Answer<()> {
    let read = Read::of(pc, id)?;
    let changed = || Refusal::conflict("state_changed");
    let button = read.button();
    let (Some(button), Some(offer)) = (button, read.offer.as_ref()) else {
        // Somebody asked for it meanwhile, or there is nothing to review any more.
        return Err(match read.pane(pc) {
            Some(_) => read.already(pc),
            None => changed(),
        });
    };
    if let Some(problem) = button.problem {
        let code = offer.refused.as_deref().unwrap_or("no_reviewer");
        return Err(Refusal::said(StatusCode::CONFLICT, code, problem));
    }
    let offered = model::ask(&read.task, offer, &AskForm::default());
    let again = button.again.as_ref();
    let mut start = match (body.readers.is_empty(), again) {
        (true, Some(again)) => again.start(),
        _ => ReviewStart::default(),
    };
    for id in &body.readers {
        let offered = offered.models.iter().map(|choice| &choice.model);
        let known = again.iter().flat_map(|again| &again.readers);
        let model = offered.chain(known).find(|model| &model_id(model) == id);
        start.readers.push(model.ok_or_else(changed)?.clone());
    }
    if body.instructions.is_some() {
        start.instructions = body.instructions;
    }
    let scope = scope_of(body.scope);
    // One that starts again keeps its scope, even when it is no longer a choice.
    let known = offered.scopes.iter().any(|choice| choice.scope == scope);
    if !known && button.again.is_none_or(|again| again.scope != scope) {
        return Err(changed());
    }
    start.scope = scope;
    match pc.start_agent_review(id, &start) {
        Ok(_) => Ok(()),
        Err(error) if is_code(&error, "review_running") => {
            Err(Read::of(pc, id).map_or_else(|why| why, |now| now.already(pc)))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn stop(pc: &Pc<'_>, id: &TaskId, body: StopReviewBody) -> Answer<()> {
    let read = Read::of(pc, id)?;
    let review = read.review().ok_or_else(Refusal::not_found)?;
    if review.execution.as_str() != body.review {
        return Err(Refusal::conflict("state_changed"));
    }
    if !review.is_running() {
        return Err(read.already(pc));
    }
    match pc.stop_agent_review(id, &body.review.as_str().into()) {
        Ok(_) => Ok(()),
        Err(error) if is_code(&error, "review_changed") => Err(Refusal::conflict("state_changed")),
        // It ended in between.
        Err(error) if is_code(&error, "no_review_running") => {
            Err(Read::of(pc, id).map_or_else(|why| why, |now| now.already(pc)))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn decide(pc: &Pc<'_>, id: &TaskId, body: DecideRemarksBody) -> Answer<Said> {
    let read = Read::of(pc, id)?;
    let review = read.review().ok_or_else(Refusal::not_found)?;
    if review.execution.as_str() != body.review {
        return Err(Refusal::conflict("state_changed"));
    }
    let mut remarks = body.remarks;
    let count = remarks.len();
    remarks.sort_unstable();
    remarks.dedup();
    let known = remarks.iter().all(|id| review.remark(*id).is_some());
    let reason = (body.reason.as_deref().map(str::trim)).filter(|reason| !reason.is_empty());
    let misplaced = reason.is_some() && body.action != RemarkGesture::Dismiss;
    if remarks.is_empty() || remarks.len() != count || !known || misplaced {
        return Err(Refusal::bad_request());
    }
    if remarks.iter().any(|id| review.outcome_of(*id).is_some()) {
        return Err(Refusal::already_answered(already_done()));
    }
    // An agent works again, or the task is over: the screen no longer offers it.
    if !matches!(read.pane(pc), Some(ReviewPane::Opinion(_))) {
        return Err(Refusal::conflict("state_changed"));
    }
    let action = match body.action {
        RemarkGesture::Fix => {
            if !body.confirmed && read.confirm_fix(pc)?.is_some() {
                return Err(Refusal::conflict("confirmation_required"));
            }
            RemarkAction::Fix
        }
        RemarkGesture::Keep => RemarkAction::KeepAsPoints,
        RemarkGesture::Dismiss => RemarkAction::Dismiss {
            reason: reason.map(str::to_owned),
        },
    };
    let shown = body.review.as_str().into();
    let decided = pc.decide_remarks(id, &shown, &remarks, &action);
    let decided = decided.map_err(handled)?;
    Ok(Said {
        text: model::decided_words(&decided, count, &action),
    })
}

fn handled(error: ClientError) -> Refusal {
    if is_code(&error, "review_changed") {
        // Another review took its place after it was read here.
        return Refusal::conflict("state_changed");
    }
    match is_code(&error, "remarks_handled") {
        true => Refusal::already_answered(already_done()),
        false => error.into(),
    }
}

/// The box "a review at the end" of a new task. Left out when the service cannot say.
pub(super) fn at_launch(pc: &Pc<'_>, project: &ProjectId) -> Option<ReviewAtLaunchView> {
    let option = pc.review_at_launch(project).unwrap_or_else(|error| {
        tracing::warn!(%error, "the review at the end of a launch is left out");
        None
    });
    let usual = model::at_launch(option.as_ref(), None)?;
    // The page shows the cost once the box is ticked.
    let cost = model::at_launch(option.as_ref(), Some(true)).and_then(|ticked| ticked.cost);
    Some(ReviewAtLaunchView {
        label: usual.label,
        ticked: usual.ticked,
        model: usual.model,
        detail: usual.detail,
        cost,
        fallback: usual.fallback,
        problem: usual.problem,
    })
}

#[cfg(test)]
mod tests {
    use honeypot_client::mock::{MockAgentReview, MockClient};
    use honeypot_core::answered::DeviceRef;

    use super::*;

    fn device() -> DeviceRef {
        DeviceRef {
            id: "phone-1".into(),
            name: "Phone".into(),
        }
    }

    /// Another run of the task waits for a longer time than the one the reviewer read.
    #[test]
    fn the_gate_is_the_one_of_the_run_reviewed() {
        let client = MockClient::new().with_agent_review(MockAgentReview::Done);
        let free = || Ok(());
        let pc = Pc::new(&client, &free, device());
        let mut read = Read::of(&pc, &"t-intervenants".into()).expect("the story");
        let review = read.review().cloned().expect("a review");
        let mut inbox = pc.inbox().expect("an inbox");
        let of_review = inbox
            .iter()
            .find(|d| Some(&d.id) == review.request.as_ref());
        let mut older = of_review.cloned().expect("the gate of the review");
        older.id = "req-older".into();
        older.execution = "exec-older".into();
        inbox.insert(0, older.clone());

        let found = gate_of(&read.task, &inbox, read.offer.as_ref());
        assert_eq!(found.map(|gate| &gate.id), review.request.as_ref());

        // The remarks go to the run reviewed: what another gate does says nothing of it.
        read.gate = Some(older);
        let asked = read.confirm_fix(&pc).expect("read");
        let unknown = effects::confirm(&[OutwardAction::Unknown], "mobile_gateway.confirm.changes");
        assert!(asked.is_some());
        assert_eq!(asked, unknown);
    }

    /// Nothing was reviewed yet: the gate is the one of the run the service would have read.
    #[test]
    fn before_a_review_the_gate_is_the_one_of_the_offer() {
        let client = MockClient::new().with_agent_review(MockAgentReview::Ask);
        let free = || Ok(());
        let pc = Pc::new(&client, &free, device());
        let read = Read::of(&pc, &"t-intervenants".into()).expect("the story");
        let newer = read.gate.clone().expect("a gate");
        let mut older = newer.clone();
        older.id = "req-older".into();
        older.execution = "exec-older".into();
        let mut offer = read.offer.clone().expect("an offer");
        offer.reviewed = Some(newer.execution.clone());
        let inbox = [older, newer.clone()];
        let found = gate_of(&read.task, &inbox, Some(&offer));
        assert_eq!(found.map(|gate| &gate.id), Some(&newer.id));
    }

    #[test]
    fn a_criterion_that_is_not_met_is_said_on_the_phone_too() {
        let failed = [model::FailedCriterion {
            text: "Criterion 1: The page shows them all.".into(),
            said: "Not met, according to Reviewer".into(),
            note: Some("The second page\nis empty.".into()),
        }];
        assert_eq!(
            summary(Some("Reviewer asks for changes.".into()), &failed).as_deref(),
            Some(
                "Reviewer asks for changes.\n\n- Criterion 1: The page shows them all. \
                 Not met, according to Reviewer. The second page is empty."
            )
        );
        assert_eq!(summary(None, &[]), None);
    }
}
