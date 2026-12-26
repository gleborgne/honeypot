//! The team of agents of a task: the offer, the agents, the choices it asks of the human. Every
//! word and every choice is `honeypot_view::team`.

use axum::http::StatusCode;
use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, TeamAnswer, WhichVersions};
use honeypot_core::answered::{AnswerEffects, OutwardAction};
use honeypot_core::team_view::{TeamProposal, TeamView, VersionAction, VersionsView};
use honeypot_core::{ExecutionId, RequestId, TaskId, TeamChoice};
use honeypot_i18n::tr;
use honeypot_view::team::{
    self as model, AgentState, Choice, Comparison, DownCard, Picks, SharedCard, Side, TeamAsk,
    Weight,
};

use super::agent_review::already_done;
use super::logbook::or_nothing;
use super::waiting_code::WaitingCode;
use super::{effects, request};
use crate::caller::Pc;
use crate::dto::*;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal, is_code};

/// The most a phone gets of one version: the service sends up to 400 kB of each.
const VERSION_LINES: usize = 2_000;
const LINE_CHARS: usize = 500;
/// Before the place of a file in the team and its run (`shared-0-<run>`), where a request has its
/// id.
const SHARED: &str = "shared-";

/// Where this request is answered. `None`: on its own page.
pub(super) fn place(
    pc: &Pc<'_>,
    decision: &Decision,
    task: Option<&BoardTask>,
) -> Option<TeamPlace> {
    if task.is_some_and(|task| offers(pc, task, decision)) {
        return Some(TeamPlace::Offer);
    }
    Some(match model::team_ask(&decision.body)? {
        TeamAsk::AgentDown { .. } | TeamAsk::SupervisorDown { .. } => TeamPlace::Team,
        TeamAsk::Versions { .. } => TeamPlace::Versions,
    })
}

/// The plan of this request waits for a choice between a team and a single agent: it is not
/// approved on its own.
pub(super) fn is_offered(pc: &Pc<'_>, decision: &Decision) -> bool {
    is_review(decision)
        && (pc.board_task(&decision.task)).is_ok_and(|task| offers(pc, &task, decision))
}

fn is_review(decision: &Decision) -> bool {
    matches!(
        decision.body,
        DecisionBody::DiffReview { .. } | DecisionBody::PlanReview { .. }
    )
}

/// The service is asked only for a task that offers a team.
fn offers(pc: &Pc<'_>, task: &BoardTask, decision: &Decision) -> bool {
    let is_gate = |offer: &TeamProposal| model::is_plan_gate(offer, &decision.id);
    is_review(decision)
        && model::offered(task).is_some()
        && (pc.team_proposal(&task.id)).is_ok_and(|offer| offer.as_ref().is_some_and(is_gate))
}

/// The line of the team on the page of its task.
pub(super) fn entry(pc: &Pc<'_>, task: &BoardTask) -> Answer<Option<TeamEntryView>> {
    if let Some(agents) = model::offered(task) {
        return Ok(Some(TeamEntryView {
            title: model::offer_sentence(agents),
            detail: model::offer_head().beside,
        }));
    }
    let Some(team) = or_nothing(pc.team(&task.id, None))? else {
        return Ok(None);
    };
    let head = model::team_head(&team);
    let asks = head.as_ref().is_some_and(|head| head.asks);
    if !(team.planned || team.over || asks) {
        return Ok(None);
    }
    Ok(Some(match head {
        Some(head) => TeamEntryView {
            title: head.title,
            detail: head.beside,
        },
        None => TeamEntryView {
            title: tr("ui.team.title"),
            detail: None,
        },
    }))
}

/// The review of the plan this offer is for, while it waits.
fn plan_of(pc: &Pc<'_>, offer: &TeamProposal) -> Answer<Option<Decision>> {
    let is_gate = |d: &Decision| model::is_plan_gate(offer, &d.id);
    Ok(pc.inbox()?.into_iter().find(is_gate))
}

/// The worst when the request is not known: the human confirms.
fn effects_of(pc: &Pc<'_>, decision: Option<&Decision>) -> AnswerEffects {
    let unknown = || vec![OutwardAction::Unknown];
    decision.map_or_else(
        || AnswerEffects {
            again: unknown(),
            next: unknown(),
            reject_ends: false,
            rejected: unknown(),
        },
        |decision| effects::of(pc, decision),
    )
}

fn no_team(task: &BoardTask) -> TeamPageView {
    TeamPageView {
        task: task.id.to_string(),
        title: task.title.clone(),
        plan: None,
        open_plan: tr("ui.team.head.open_plan"),
        offer: None,
        team: None,
    }
}

/// The team that asks this, or has these versions: a task may have had another one since.
pub(crate) fn view_of(pc: &Pc<'_>, id: &TaskId, name: &str) -> Answer<TeamPageView> {
    let Some(run) = run_of(pc, id, name)? else {
        return view(pc, id);
    };
    let team = or_nothing(pc.team(id, Some(&run)))?;
    Ok(TeamPageView {
        team: team.map(|team| detail(pc, &team)).transpose()?,
        ..no_team(&pc.board_task(id)?)
    })
}

/// The offer while it waits, else the last team.
pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<TeamPageView> {
    let task = pc.board_task(id)?;
    let mut view = no_team(&task);
    if model::offered(&task).is_some()
        && let Some(proposal) = or_nothing(pc.team_proposal(id))?
    {
        let plan = plan_of(pc, &proposal)?;
        view.plan = plan.as_ref().map(|plan| plan.id.to_string());
        let confirm = confirm_start(pc, plan.as_ref());
        let code = code_of(pc, plan.as_ref())?;
        view.offer = Some(offer_view(&proposal, code.revision(), confirm));
        return Ok(view);
    }
    if let Some(team) = or_nothing(pc.team(id, None))? {
        view.team = Some(detail(pc, &team)?);
    }
    Ok(view)
}

fn confirm_start(pc: &Pc<'_>, plan: Option<&Decision>) -> Option<Confirm> {
    let next = effects_of(pc, plan).next;
    effects::confirm(&next, "mobile_gateway.confirm.approve")
}

/// The code that waits with the plan: both answers approve it. Nothing without a review.
fn code_of(pc: &Pc<'_>, plan: Option<&Decision>) -> Answer<WaitingCode> {
    plan.map_or_else(
        || Ok(WaitingCode::default()),
        |plan| WaitingCode::of(pc, plan),
    )
}

fn offer_view(
    proposal: &TeamProposal,
    seen: Option<String>,
    confirm: Option<Confirm>,
) -> TeamOfferView {
    let offer = model::offer(proposal, &Picks::new());
    TeamOfferView {
        document: proposal.document.clone(),
        version: proposal.version,
        seen,
        lead: format!("{}. {}", offer.title, offer.question),
        parts: (offer.parts.into_iter())
            .map(|part| TeamPartView {
                name: part.name,
                model: part.model,
                work: part.work.map(|work| without_folders(&work)),
                detail: without_folders(&part.detail),
            })
            .collect(),
        apart: offer.apart,
        fallback: offer.fallback,
        cost: offer.cost,
        start: offer.start,
        alone: offer.alone,
        confirm,
    }
}

fn detail(pc: &Pc<'_>, team: &TeamView) -> Answer<TeamDetailView> {
    let page = model::team_page(team);
    let inbox = match page.down.is_empty() {
        true => Vec::new(),
        false => pc.inbox()?,
    };
    let down = page.down.into_iter().filter_map(|card| {
        let request = card.request.clone()?;
        let decision = inbox.iter().find(|decision| decision.id == request);
        let effects = effects_of(pc, decision);
        Some(down_view(card, &request, &effects))
    });
    Ok(TeamDetailView {
        run: team.execution.to_string(),
        down: down.collect(),
        versions: page.versions.map(|card| VersionsCardView {
            which: card.request.to_string(),
            title: card.title,
            at: card.at,
            text: card.text,
            compare: card.compare,
            kept: card.kept,
            more: card.more,
        }),
        groups: (model::team_groups(team).into_iter())
            .map(|group| TeamGroupView {
                title: group.title,
                agents: group.agents.into_iter().map(agent_view).collect(),
            })
            .collect(),
        shared: (page.shared.into_iter())
            .map(|card| shared_view(team, card))
            .collect(),
    })
}

fn agent_view(card: model::AgentCard) -> TeamAgentView {
    TeamAgentView {
        id: card.id,
        name: card.name,
        state: match card.state {
            AgentState::Works => TeamAgentState::Works,
            AgentState::Waits => TeamAgentState::Waits,
            AgentState::Done => TeamAgentState::Done,
            AgentState::Failed => TeamAgentState::Failed,
        },
        time: card.time,
        words: without_folders(&card.words),
        open: card.open,
        spoken: without_folders(&card.spoken),
    }
}

fn down_view(card: DownCard, request: &RequestId, effects: &AnswerEffects) -> AgentDownView {
    AgentDownView {
        agent: card.agent,
        request: request.to_string(),
        title: card.title,
        at: card.at,
        text: without_folders(&card.text),
        choices: (card.choices.into_iter())
            .map(|choice| AgentDownChoice {
                choice: choice_view(choice.choice),
                primary: choice.weight == Weight::Main,
                confirm: confirm_choice(choice.choice, effects),
                label: choice.label,
                does: choice.does,
            })
            .collect(),
    }
}

/// Going on without an agent goes on with what follows; to start it again does its work first.
fn confirm_choice(choice: TeamChoice, effects: &AnswerEffects) -> Option<Confirm> {
    match choice {
        TeamChoice::Restart => {
            let all = [effects.again.clone(), effects.next.clone()].concat();
            effects::confirm(&all, "mobile_gateway.confirm.retry")
        }
        TeamChoice::LetSupervisor | TeamChoice::WithoutIt => {
            effects::confirm(&effects.next, "mobile_gateway.confirm.skip")
        }
    }
}

fn choice_view(choice: TeamChoice) -> TeamChoiceView {
    match choice {
        TeamChoice::Restart => TeamChoiceView::Restart,
        TeamChoice::LetSupervisor => TeamChoiceView::LetSupervisor,
        TeamChoice::WithoutIt => TeamChoiceView::WithoutIt,
    }
}

fn choice_of(choice: TeamChoiceView) -> TeamChoice {
    match choice {
        TeamChoiceView::Restart => TeamChoice::Restart,
        TeamChoiceView::LetSupervisor => TeamChoice::LetSupervisor,
        TeamChoiceView::WithoutIt => TeamChoice::WithoutIt,
    }
}

fn shared_view(team: &TeamView, card: SharedCard) -> SharedFileView {
    let compare = card.compare.and_then(|compare| {
        Some(CompareLink {
            which: name_of(team, &compare.which)?,
            label: compare.label,
            spoken: compare.spoken,
        })
    });
    SharedFileView {
        path: card.path,
        text: card.text,
        detail: card.detail,
        compare,
    }
}

/// How the phone names two versions: never by a path.
fn name_of(team: &TeamView, which: &WhichVersions) -> Option<String> {
    match which {
        WhichVersions::Request(request) => Some(request.to_string()),
        WhichVersions::Shared { repo, path, .. } => {
            let same = |s: &honeypot_core::team_view::SharedFile| {
                &s.file.repo == repo && &s.file.path == path
            };
            let at = team.shared.iter().position(same)?;
            Some(format!("{SHARED}{at}-{}", team.execution))
        }
    }
}

/// The place of a file two agents wrote, and the run of its team.
fn shared_of(name: &str) -> Option<(usize, ExecutionId)> {
    let (at, run) = name.strip_prefix(SHARED)?.split_once('-')?;
    Some((at.parse().ok()?, run.into()))
}

/// The run a request or two versions are of. `None`: nobody knows it any more.
fn run_of(pc: &Pc<'_>, id: &TaskId, name: &str) -> Answer<Option<ExecutionId>> {
    if let Some((_, run)) = shared_of(name) {
        return Ok(Some(run));
    }
    let request: RequestId = name.into();
    let mut inbox = pc.inbox()?.into_iter();
    if let Some(waits) = inbox.find(|d| d.id == request && &d.task == id) {
        return Ok(Some(waits.execution));
    }
    or_nothing(pc.answered(&request).map(|answered| answered.execution))
}

/// `None`: these versions are not of this team.
fn named(team: &TeamView, name: &str) -> Option<WhichVersions> {
    let settled = team.versions.iter().find(|v| v.request.as_str() == name);
    if let Some(versions) = settled {
        return Some(WhichVersions::Request(versions.request.clone()));
    }
    let (at, _) = shared_of(name).filter(|(_, run)| run == &team.execution)?;
    let shared = team.shared.get(at).filter(|s| !s.file.same_copy)?;
    Some(WhichVersions::Shared {
        execution: team.execution.clone(),
        repo: shared.file.repo.clone(),
        path: shared.file.path.clone(),
        between: None,
    })
}

pub(crate) fn answer(pc: &Pc<'_>, id: &TaskId, body: &AnswerTeamBody) -> Answer<()> {
    let already = || Refusal::already_answered(already_done());
    let changed = || Refusal::conflict("state_changed");
    let task = pc.board_task(id)?;
    let proposal = pc.team_proposal(id)?.ok_or_else(already)?;
    if model::offered(&task).is_none() {
        return Err(already());
    }
    if (&proposal.document, proposal.version) != (&body.document, body.version) {
        return Err(changed());
    }
    let plan = plan_of(pc, &proposal)?;
    let code = code_of(pc, plan.as_ref())?;
    if let Some(why) = code.forbids(AnswerKind::Approve) {
        return Err(Refusal::conflict(why));
    }
    // The service looks once more when it takes the answer.
    if body.seen != code.revision() {
        return Err(Refusal::conflict("code_changed"));
    }
    if !body.confirmed && confirm_start(pc, plan.as_ref()).is_some() {
        return Err(Refusal::conflict("confirmation_required"));
    }
    let answer = TeamAnswer {
        seen: body.seen.clone(),
        device: Some(pc.device.clone()),
        ..model::answer(&proposal, &Picks::new(), body.start)
    };
    match pc.answer_team(id, &answer) {
        Ok(_) => Ok(()),
        Err(error) if is_code(&error, "no_team_proposal") => Err(already()),
        Err(error) if is_code(&error, "team_plan_changed") => Err(changed()),
        Err(error) => Err(error.into()),
    }
}

fn not_offered() -> Refusal {
    Refusal::new(StatusCode::BAD_REQUEST, "not_a_choice")
}

/// The team this request or these versions are of. 404 when it is not one of this task.
fn team_of(pc: &Pc<'_>, id: &TaskId, name: &str) -> Answer<TeamView> {
    let run = run_of(pc, id, name)?;
    pc.team(id, run.as_ref())?.ok_or_else(Refusal::not_found)
}

pub(crate) fn choose(
    pc: &Pc<'_>,
    id: &TaskId,
    agent: &str,
    body: &ChooseForAgentBody,
) -> Answer<()> {
    let team = or_nothing(pc.team(id, Some(&body.run.as_str().into())))?
        .ok_or_else(|| Refusal::conflict("state_changed"))?;
    if !team.agents.iter().any(|member| member.id == agent) {
        return Err(Refusal::not_found());
    }
    let asked: RequestId = body.request.as_str().into();
    let card = model::down_cards(&team)
        .into_iter()
        .find(|card| card.agent == agent)
        .ok_or_else(|| Refusal::already_answered(already_done()))?;
    if card.request.as_ref() != Some(&asked) {
        return Err(Refusal::conflict("state_changed"));
    }
    let wanted = choice_of(body.choice);
    let offered = |choice: &Choice| choice.choice == wanted;
    if !card.choices.iter().any(offered) {
        return Err(not_offered());
    }
    let decision = pc.inbox()?.into_iter().find(|d| d.id == asked);
    let effects = effects_of(pc, decision.as_ref());
    if !body.confirmed && confirm_choice(wanted, &effects).is_some() {
        return Err(Refusal::conflict("confirmation_required"));
    }
    let of = (&team.execution, agent);
    match pc.choose_for_agent_from(&pc.device, id, of, &asked, wanted) {
        Ok(()) => Ok(()),
        Err(error) if is_code(&error, "agent_not_down") => {
            Err(Refusal::already_answered(already_done()))
        }
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn versions(pc: &Pc<'_>, id: &TaskId, name: &str) -> Answer<VersionsPageView> {
    let team = team_of(pc, id, name)?;
    let which = named(&team, name).ok_or_else(Refusal::not_found)?;
    let versions = pc.versions(id, &which)?;
    let Comparison {
        detail,
        left,
        right,
        settle,
        read_only,
        ..
    } = model::comparison(&versions, Some(&team), false);
    let settle = settle
        .map(|settle| -> Answer<SettleView> {
            let [keep_left, keep_right] = settle.keep;
            let (say, example) = settle.say.map(|say| (say.label, say.example)).unzip();
            Ok(SettleView {
                confirm: confirm_settle(pc, &settle.request)?,
                request: settle.request.to_string(),
                keep_left: keep_left.label,
                keep_right: keep_right.label,
                say,
                example,
                on_pc: settle.unite.map(|unite| unite.on_phone),
                kept: settle.kept,
            })
        })
        .transpose()?;
    Ok(VersionsPageView {
        task: id.to_string(),
        path: versions.path.clone(),
        detail,
        left: version_view(left),
        right: version_view(right),
        settle,
        read_only,
    })
}

fn version_view(side: Side) -> VersionView {
    let mut cut = side.lines.len() > VERSION_LINES;
    let lines = side.lines.iter().take(VERSION_LINES).map(|line| {
        let text = match line.text.char_indices().nth(LINE_CHARS) {
            Some((end, _)) => {
                cut = true;
                format!("{}…", &line.text[..end])
            }
            None => line.text.clone(),
        };
        VersionLine {
            text,
            added: line.added,
        }
    });
    let lines = lines.collect();
    VersionView {
        title: side.title,
        said: side.said.map(|said| without_folders(&said)),
        lines,
        note: side.note.or_else(|| cut.then(|| tr("ui.team.compare.cut"))),
    }
}

/// The team goes on once the versions are settled.
fn confirm_settle(pc: &Pc<'_>, request: &RequestId) -> Answer<Option<Confirm>> {
    let decision = pc.inbox()?.into_iter().find(|d| &d.id == request);
    let next = effects_of(pc, decision.as_ref()).next;
    Ok(effects::confirm(&next, "mobile_gateway.confirm.reply"))
}

/// Never a file made by hand: what `honeypot_view` offers for it stays on the PC.
pub(crate) fn settle(
    pc: &Pc<'_>,
    id: &TaskId,
    name: &str,
    body: &SettleVersionsBody,
) -> Answer<()> {
    let team = team_of(pc, id, name)?;
    let of_team = |v: &&honeypot_core::team_view::VersionsToSettle| v.request.as_str() == name;
    let waits = (team.versions.iter().find(of_team)).ok_or_else(Refusal::not_found)?;
    let request = &waits.request;
    if !waits.open {
        return Err(gone(pc, request));
    }
    let shown: VersionsView = pc.versions(id, &WhichVersions::Request(request.clone()))?;
    let comparison = model::comparison(&shown, Some(&team), false);
    let Some(offered) = comparison.settle else {
        return Err(Refusal::conflict("state_changed"));
    };
    let words = body.text.as_deref().map(str::trim).unwrap_or_default();
    let action = match body.keep {
        VersionGesture::Left | VersionGesture::Right if !words.is_empty() => {
            return Err(Refusal::bad_request());
        }
        VersionGesture::Left => VersionAction::Left,
        VersionGesture::Right => VersionAction::Right,
        VersionGesture::Say if offered.say.is_none() => {
            return Err(not_offered());
        }
        VersionGesture::Say if words.is_empty() => {
            return Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed"));
        }
        VersionGesture::Say => VersionAction::Say {
            text: words.to_owned(),
        },
    };
    if !body.confirmed && confirm_settle(pc, request)?.is_some() {
        return Err(Refusal::conflict("confirmation_required"));
    }
    match pc.settle_versions_from(&pc.device, id, request, &action) {
        Ok(_) => Ok(()),
        Err(error) if is_code(&error, "unknown_versions") => Err(gone(pc, request)),
        Err(error) => Err(request::taken(pc, request, error)),
    }
}

/// Settled already, by whom when the PC knows it.
fn gone(pc: &Pc<'_>, request: &RequestId) -> Refusal {
    let refusal = request::unknown_or_answered(pc, request);
    match refusal.code.as_str() {
        "unknown_request" => Refusal::already_answered(already_done()),
        _ => refusal,
    }
}
