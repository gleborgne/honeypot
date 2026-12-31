//! The team of the demo: one task in the state each mockup shows ([`MockTeam`]). What the human
//! answers changes what the next reading shows.

use honeypot_core::projection::{
    AgentDown, HandBackRecord, LaneSpan, LaneState, SharedCopy, WaitReason,
};
use honeypot_core::team_plan::{PartItem, TeamPart};
use honeypot_core::team_view::{
    LineRange, MarkedFile, MemberDown, ProposedPart, SharedFile, TeamAgent, TeamMember,
    TeamProposal, TeamView, VersionAction, VersionSide, VersionsToSettle, VersionsView,
};
use honeypot_core::{
    AgentRole, AgentRunStatus, ExecutionId, ExecutionStatus, HandBack, HarnessKind, RequestId,
    TaskId, TeamChoice, VersionChoice,
};
use jiff::Timestamp;

use super::sample::{activity, task};
use super::{MockClient, State, exec_id, mock_ago, remote};
use crate::board::TaskAgent;
use crate::team::{TeamAnswer, TeamClient, WhichVersions};
use crate::{Answer, ClientError, ClientResult, TaskCard};

mod earlier;
mod story;
mod talk;

pub(super) const TASK: &str = "t-intervenants";
const LEAD: &str = "lead-1";
const SCREEN: &str = "dev-2";
const SERVICE: &str = "dev-3";
const WORDS: &str = "dev-4";
const REPO: &str = "honeypot";
const FILE: &str = "src/Speakers.tsx";
const VERSIONS: &str = "req-versions";

const SCREEN_TEXT: &str = "export function Speakers({ all }) {
  const [query, setQuery] = useState('');
  const shown = all.filter((s) =>
    matches(s, query));
  return (
    <Search onType={setQuery} />
    <List items={shown} />
  );
}
";
const SERVICE_TEXT: &str = "export function Speakers({ all }) {
  const shown = useMemo(
    () => [...all].sort(byName),
    [all]);
  return (
    <List items={shown} />
    <Count of={shown.length} />
  );
}
";

const WORDS_TEXT: &str = "export function Speakers({ all }) {
  const { t } = useTranslation();
  return (
    <section>
      <h2>{t('speakers.title')}</h2>
      <List items={all} />
    </section>
  );
}
";

/// The mockups of the team, and what they do not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockTeam {
    /// The plan is ready: three agents?
    Proposal,
    /// The same plan, the run that wrote it is over: nothing waits for the human.
    IdleProposal,
    /// Two agents at work, one that finished, a file in two copies.
    Working,
    /// The same, a third agent in the file.
    ThreeCopies,
    /// Service failed: three choices.
    Failed,
    /// The supervisor failed: two choices.
    SupervisorStopped,
    /// Two versions the supervisor cannot unite.
    TwoVersions,
    /// The same without a supervisor: the human unites the file.
    Alone,
    /// The team is over, its work waits for the human.
    Over,
    /// One agent: no team, and none offered.
    NoTeam,
}

impl MockTeam {
    pub fn of_screen(name: &str) -> Option<Self> {
        Some(match name {
            "team-proposal" => Self::Proposal,
            "team-proposal-idle" => Self::IdleProposal,
            "team" => Self::Working,
            "team-three" => Self::ThreeCopies,
            "team-failed" => Self::Failed,
            "team-supervisor" => Self::SupervisorStopped,
            "team-versions" => Self::TwoVersions,
            "team-alone" => Self::Alone,
            "team-over" => Self::Over,
            "team-none" => Self::NoTeam,
            _ => return None,
        })
    }

    fn status(self) -> ExecutionStatus {
        match self {
            Self::Working | Self::ThreeCopies | Self::NoTeam => ExecutionStatus::Running,
            Self::Proposal | Self::Over => ExecutionStatus::WaitingReview,
            Self::IdleProposal => ExecutionStatus::Succeeded,
            _ => ExecutionStatus::WaitingAnswer,
        }
    }

    fn offers(self) -> bool {
        matches!(self, Self::Proposal | Self::IdleProposal)
    }

    fn has_versions(self) -> bool {
        matches!(self, Self::TwoVersions | Self::Alone)
    }
}

pub(super) struct Demo {
    proposal: Option<TeamProposal>,
    /// The run that wrote the plan waits for its review.
    reviewed: bool,
    view: Option<TeamView>,
    /// The team of a run before this one, whose requests still wait.
    earlier: Option<TeamView>,
    /// The file to unite was opened, then found with its marks once.
    opened: bool,
    checked: bool,
    /// Counts what the human did: what was to come next may not come any more.
    turn: u32,
}

impl Demo {
    fn of(case: MockTeam) -> Self {
        let team = !case.offers() && case != MockTeam::NoTeam;
        Self {
            // Nothing waits for the human in an idle task.
            proposal: case.offers().then(|| TeamProposal {
                request: (case == MockTeam::Proposal).then(|| story::PLAN_GATE.into()),
                ..proposal()
            }),
            reviewed: case == MockTeam::Proposal,
            view: team.then(|| view(case)),
            earlier: None,
            opened: false,
            checked: false,
            turn: 0,
        }
    }

    /// How many agents the card offers.
    pub(super) fn offered(&self, card: &TaskCard) -> Option<u32> {
        let proposal = self.proposal.as_ref().filter(|_| is_story(&card.id))?;
        u32::try_from(proposal.parts.len()).ok()
    }

    /// The agents of the card, for the lists that show them.
    pub(super) fn agents(&self, card: &TaskCard) -> Option<Vec<TaskAgent>> {
        let view = self.view.as_ref().filter(|_| is_story(&card.id))?;
        Some(view.agents.iter().map(task_agent).collect())
    }

    fn member(&mut self, run: &ExecutionId, agent: &str) -> ClientResult<&mut TeamMember> {
        let agents = self.of_run(run)?.agents.iter_mut();
        agents
            .into_iter()
            .find(|m| m.id == agent)
            .ok_or_else(|| ClientError::NotFound(agent.to_owned()))
    }
}

fn is_story(task: &TaskId) -> bool {
    task.as_str() == TASK
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: "demo".into(),
    }
}

fn minutes(ago: i64) -> Timestamp {
    mock_ago(ago * 60)
}

fn on(model: &str) -> TeamAgent {
    TeamAgent {
        profile: "dev".into(),
        harness: Some(HarnessKind::Claude),
        model: Some(model.into()),
    }
}

fn proposal() -> TeamProposal {
    let part = |title: &str, model: &str, items: &[(u32, &str)], files: &[&str]| ProposedPart {
        part: TeamPart {
            id: items[0].0.to_string(),
            title: title.into(),
            items: items
                .iter()
                .map(|(number, title)| PartItem {
                    id: number.to_string(),
                    number: *number,
                    title: (*title).into(),
                })
                .collect(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
        },
        agent: on(model),
    };
    TeamProposal {
        document: "plan".into(),
        version: 1,
        request: Some(story::PLAN_GATE.into()),
        title: "Page des intervenants".into(),
        supervisor: on("opus"),
        parts: vec![
            part(
                "Écran",
                "sonnet",
                &[
                    (2, "Liste"),
                    (3, "Recherche"),
                    (5, "Fiche d'un intervenant"),
                ],
                &[FILE, "src/Card.tsx"],
            ),
            part(
                "Service",
                "sonnet",
                &[(1, "Lecture et tri des intervenants")],
                &["api/speakers.cs"],
            ),
            part(
                "Textes",
                "haiku",
                &[(4, "Textes en français et en anglais")],
                &["fr.json", "en.json"],
            ),
        ],
        fallbacks: Vec::new(),
        cost: None,
    }
}

/// Spans that follow each other: each one starts, in minutes ago, when the one before ends.
fn spans(states: &[(LaneState, i64)]) -> Vec<LaneSpan> {
    let next = states.iter().skip(1).map(Some).chain([None]);
    states
        .iter()
        .zip(next)
        .map(|((state, from), next)| {
            let over = matches!(state, LaneState::Done | LaneState::Failed);
            let end = next.map(|(_, at)| *at).or(over.then_some(*from));
            LaneSpan {
                state: state.clone(),
                from: minutes(*from),
                to: end.map(minutes),
            }
        })
        .collect()
}

fn waits(reason: WaitReason, on: &[&str]) -> LaneState {
    LaneState::Waiting {
        reason,
        on: on.iter().map(|a| (*a).to_owned()).collect(),
    }
}

fn member(id: &str, label: &str, model: &str, spans: Vec<LaneSpan>) -> TeamMember {
    let status = match spans.last().map(|span| &span.state) {
        Some(LaneState::Done) => AgentRunStatus::Succeeded,
        Some(LaneState::Failed) => AgentRunStatus::Failed,
        Some(LaneState::Waiting { .. }) => AgentRunStatus::Asleep,
        _ => AgentRunStatus::Running,
    };
    TeamMember {
        id: id.into(),
        label: Some(label.into()),
        agent: on(model),
        leads: id == LEAD,
        parent: (id != LEAD).then(|| LEAD.into()),
        worktree: (id != LEAD).then(|| label.to_lowercase().replace('é', "e")),
        status,
        done: 0,
        total: 0,
        current: None,
        spans,
        hand_back: None,
        down: None,
    }
}

fn handed(minutes_ago: i64, done: &str, risk: Option<&str>, files: &[&str]) -> HandBackRecord {
    HandBackRecord {
        at: minutes(minutes_ago),
        hand_back: HandBack {
            done: vec![done.into()],
            risks: risk.map(str::to_owned).into_iter().collect(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            ..HandBack::default()
        },
    }
}

fn down(reason: &str, choices: &[TeamChoice], request: &str, remaining: u32) -> MemberDown {
    MemberDown {
        what: AgentDown {
            reason: reason.into(),
            at: minutes(13),
            choice: None,
            chosen_at: None,
        },
        choices: choices.to_vec(),
        request: Some(RequestId::from(request)),
        remaining,
    }
}

fn view(case: MockTeam) -> TeamView {
    use LaneState::{Done, Failed, Working};
    let finished = case.has_versions() || case == MockTeam::Over;
    let lead = match case {
        MockTeam::SupervisorStopped | MockTeam::Alone => {
            let children = waits(WaitReason::Children, &[SCREEN, SERVICE]);
            spans(&[(Working, 38), (children, 34), (Failed, 13)])
        }
        MockTeam::TwoVersions => {
            let children = waits(WaitReason::Children, &[SCREEN, SERVICE]);
            let human = waits(WaitReason::Human, &[]);
            spans(&[(Working, 38), (children, 34), (Working, 6), (human, 5)])
        }
        MockTeam::Over => {
            let children = waits(WaitReason::Children, &[SCREEN, SERVICE]);
            spans(&[(Working, 38), (children, 34), (Working, 6), (Done, 1)])
        }
        MockTeam::Failed => {
            let both = waits(WaitReason::Children, &[SCREEN, SERVICE]);
            let one = waits(WaitReason::Children, &[SCREEN]);
            spans(&[(Working, 38), (both, 34), (one, 13)])
        }
        _ => {
            let children = waits(WaitReason::Children, &[SCREEN, SERVICE]);
            spans(&[(Working, 38), (children, 34)])
        }
    };
    let waited = waits(WaitReason::Children, &[SERVICE]);
    let mut screen = vec![(Working, 34), (waited, 13), (Working, 7)];
    let mut service = vec![(Working, 34)];
    if finished {
        screen.push((Done, 6));
        service.push((Done, 9));
    } else if case == MockTeam::Failed {
        service.push((Failed, 13));
    }
    let mut lead = member(LEAD, "Superviseur", "opus", lead);
    let mut screen = member(SCREEN, "Écran", "sonnet", spans(&screen));
    let mut service = member(SERVICE, "Service", "sonnet", spans(&service));
    let mut words = member(
        WORDS,
        "Textes",
        "haiku",
        spans(&[(Working, 34), (Done, 25)]),
    );
    (screen.total, service.total) = (5, 6);
    (words.done, words.total) = (4, 4);
    words.hand_back = Some(handed(
        25,
        "42 textes, en français et en anglais.",
        Some("« Speaker » est traduit par « Intervenant » partout."),
        &["fr.json", "en.json"],
    ));
    if finished {
        (screen.done, service.done) = (5, 6);
        screen.hand_back = Some(handed(
            6,
            "Filtre la liste avec la recherche",
            None,
            &[FILE, "src/Card.tsx"],
        ));
        service.hand_back = Some(handed(
            9,
            "Trie la liste par nom",
            None,
            &["api/speakers.cs", FILE],
        ));
    } else {
        (screen.done, service.done) = (1, 2);
        screen.current = Some("Écrit la recherche".into());
        service.current = Some("Lance les tests".into());
    }
    if case == MockTeam::Failed {
        use TeamChoice::{LetSupervisor, Restart, WithoutIt};
        service.current = None;
        service.down = Some(down(
            "La base de test ne répond pas",
            &[Restart, LetSupervisor, WithoutIt],
            "req-service",
            4,
        ));
    }
    if matches!(case, MockTeam::SupervisorStopped | MockTeam::Alone) {
        let choices = [TeamChoice::Restart, TeamChoice::WithoutIt];
        let mut stopped = down(
            "L'outil de l'agent s'est arrêté",
            &choices,
            "req-superviseur",
            0,
        );
        if case == MockTeam::Alone {
            choose(&mut stopped, TeamChoice::WithoutIt, minutes(12));
        }
        lead.down = Some(stopped);
    }
    let alone = case == MockTeam::Alone;
    let mut writers = vec![SCREEN.into(), SERVICE.into()];
    if case == MockTeam::ThreeCopies {
        writers.push(WORDS.into());
    }
    TeamView {
        execution: exec_id(TASK),
        planned: true,
        over: case == MockTeam::Over,
        started_at: Some(minutes(38)),
        now: mock_ago(0),
        supervisor: Some(LEAD.into()),
        without_supervisor: alone,
        agents: vec![lead, screen, service, words],
        shared: vec![SharedFile {
            file: SharedCopy {
                repo: REPO.into(),
                path: FILE.into(),
                agents: writers,
                same_copy: false,
                told_at: minutes(18),
            },
            united: case == MockTeam::Over,
        }],
        versions: (case.has_versions())
            .then(|| VersionsToSettle {
                request: VERSIONS.into(),
                repo: REPO.into(),
                path: FILE.into(),
                left: Some(SCREEN.into()),
                right: Some(SERVICE.into()),
                alone,
                found_at: minutes(5),
                open: true,
                choice: None,
                chosen_at: None,
            })
            .into_iter()
            .collect(),
    }
}

fn choose(down: &mut MemberDown, choice: TeamChoice, at: Timestamp) {
    down.what.choice = Some(choice);
    down.what.chosen_at = Some(at);
    down.choices.clear();
    down.request = None;
}

fn task_agent(member: &TeamMember) -> TaskAgent {
    let last = member.spans.last();
    TaskAgent {
        id: member.id.clone(),
        name: member.agent.profile.clone(),
        step: None,
        role: match member.leads {
            true => AgentRole::Supervisor,
            false => AgentRole::SubAgent,
        },
        status: member.status,
        repo: None,
        parent: member.parent.clone(),
        label: member.label.clone(),
        worktree: member.worktree.clone(),
        worker: false,
        progress: None,
        harness: (member.agent.model.as_ref()).map(|model| format!("claude · {model}")),
        last_activity_at: last.map(|span| span.to.unwrap_or(mock_ago(20))),
        pulse: Default::default(),
        wait: last.and_then(|span| match &span.state {
            LaneState::Waiting { reason, on } => Some(honeypot_core::projection::AgentWait {
                reason: *reason,
                since: Some(span.from),
                agents: on.clone(),
            }),
            _ => None,
        }),
        requests: Default::default(),
        shared_files: Vec::new(),
    }
}

/// The lines each version has more, as the mockup marks them.
/// The file as this agent has it.
fn version_of(agent: &str) -> VersionSide {
    let search = "Filtre la liste avec la recherche";
    match agent {
        SERVICE => side(
            SERVICE,
            "Service",
            "Trie la liste par nom",
            SERVICE_TEXT,
            &[(2, 4), (7, 7)],
        ),
        WORDS => side(
            WORDS,
            "Textes",
            "Traduit le titre de la liste",
            WORDS_TEXT,
            &[(2, 2), (5, 5)],
        ),
        _ => side(SCREEN, "Écran", search, SCREEN_TEXT, &[(2, 4), (6, 6)]),
    }
}

fn side(agent: &str, label: &str, said: &str, text: &str, added: &[(u32, u32)]) -> VersionSide {
    VersionSide {
        agent: Some(agent.into()),
        label: Some(label.into()),
        said: Some(said.into()),
        text: Some(text.into()),
        added: (added.iter())
            .map(|&(from, to)| LineRange { from, to })
            .collect(),
        ..VersionSide::default()
    }
}

impl State {
    /// The agents of the run, when it is the one of the team.
    pub(super) fn team_run(&self, run: &ExecutionId) -> Option<Vec<TaskAgent>> {
        let view = self.team.as_ref()?.view.as_ref();
        let view = view.filter(|view| view.execution == *run)?;
        Some(view.agents.iter().map(task_agent).collect())
    }

    /// The agents of the card, when it is the one of the team.
    pub(super) fn team_agents(&self, card: &TaskCard) -> Option<Vec<TaskAgent>> {
        self.team.as_ref()?.agents(card)
    }

    fn team_of(&mut self, task: &TaskId) -> ClientResult<&mut Demo> {
        let demo = self.team.as_mut().filter(|_| is_story(task));
        demo.ok_or_else(|| ClientError::NotFound("team".into()))
    }
}

impl MockClient {
    /// A demo with the task of the team, in the state of a mockup.
    pub fn with_team(self, case: MockTeam) -> Self {
        let mut state = self.lock();
        let status = Some(case.status());
        let title = "Page des intervenants";
        let mut card = task(TASK, "honeypot", title, "dev", status, 0, None, vec![]);
        card.activity = activity(1, 38, 20, 38);
        card.activity.execution = Some(exec_id(TASK));
        state.tasks.insert(0, card);
        state.team = Some(Demo::of(case));
        if case != MockTeam::NoTeam {
            state.board.add_document(TASK.into(), talk::plan_document());
        }
        let talks = talk::talks();
        let theirs = |id: &String| talks.iter().any(|(agent, _)| agent == id);
        state.agent_chats.retain(|(id, _)| !theirs(id));
        state.agent_chats.extend(talks);
        // Nothing but the team stops this task.
        state.claude_paused = false;
        state.team_task_is(case.status());
        drop(state);
        self
    }
}

impl TeamClient for MockClient {
    fn team_proposal(&self, task: &TaskId) -> ClientResult<Option<TeamProposal>> {
        let mut state = self.lock();
        Ok(state.team_of(task).ok().and_then(|t| t.proposal.clone()))
    }

    fn answer_team(&self, task: &TaskId, answer: &TeamAnswer) -> ClientResult<ExecutionId> {
        let mut state = self.lock();
        let team = state.team_of(task)?;
        let offered = team
            .proposal
            .take()
            .ok_or_else(|| refused("no_team_proposal"))?;
        let seen = (answer.document.as_deref(), answer.version);
        if seen != (Some(offered.document.as_str()), Some(offered.version)) {
            team.proposal = Some(offered);
            return Err(refused("team_plan_changed"));
        }
        if answer.start {
            let mut view = view(MockTeam::Working);
            for pick in &answer.parts {
                let part = offered.parts.iter().find(|p| p.part.id == pick.id);
                let title = part.map(|p| p.part.title.as_str());
                let mut agents = view.agents.iter_mut();
                if let Some(agent) = agents.find(|a| a.label.as_deref() == title) {
                    agent.agent.model = Some(pick.model.clone());
                }
            }
            team.view = Some(view);
        }
        state.team_task_is(ExecutionStatus::Running);
        drop(state);
        if answer.start {
            self.after_start();
        }
        Ok(exec_id(TASK))
    }

    fn team(&self, task: &TaskId, run: Option<&ExecutionId>) -> ClientResult<Option<TeamView>> {
        let mut state = self.lock();
        let Ok(team) = state.team_of(task) else {
            return Ok(None);
        };
        match run {
            Some(run) => Ok(Some(team.of_run(run)?.clone())),
            None => Ok(team.view.clone()),
        }
    }

    fn choose_for_agent(
        &self,
        task: &TaskId,
        run: &ExecutionId,
        agent: &str,
        request: Option<&RequestId>,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let mut state = self.lock();
        let team = state.team_of(task)?;
        let member = team.member(run, agent)?;
        let leads = member.leads;
        let down = member.down.as_mut();
        let down =
            down.filter(|down| down.choices.contains(&choice) && down.request.as_ref() == request);
        let down = down.ok_or_else(|| refused("agent_not_down"))?;
        let asked = down.request.clone();
        choose(down, choice, Timestamp::now());
        if choice == TeamChoice::Restart {
            story::works_again(member);
        }
        team.of_run(run)?.without_supervisor |= leads && choice == TeamChoice::WithoutIt;
        let goes_on = !team.is_earlier(run);
        if let Some(request) = asked {
            remote::note(&mut state.answers, &request, Some(run), &Answer::Retry);
        }
        state.team_task_is(ExecutionStatus::Running);
        drop(state);
        if goes_on {
            self.after_choice(leads, choice);
        }
        Ok(())
    }

    fn restart_supervisor(
        &self,
        task: &TaskId,
        execution: &ExecutionId,
        request: Option<&RequestId>,
    ) -> ClientResult<()> {
        self.choose_for_agent(task, execution, LEAD, request, TeamChoice::Restart)
    }

    fn versions(&self, task: &TaskId, which: &WhichVersions) -> ClientResult<VersionsView> {
        let mut state = self.lock();
        let view = state.team_of(task)?.that_shows(which)?;
        let asked = match which {
            WhichVersions::Request(id) => {
                let found = view.versions.iter().find(|v| v.request == *id);
                Some(found.ok_or_else(|| refused("unknown_versions"))?)
            }
            WhichVersions::Shared { path, .. } if path == FILE => None,
            WhichVersions::Shared { .. } => return Err(refused("unknown_versions")),
        };
        let (left, right) = match which {
            WhichVersions::Shared {
                between: Some((left, right)),
                ..
            } => (left.as_str(), right.as_str()),
            _ => (SCREEN, SERVICE),
        };
        let open = asked.is_some_and(|v| v.open);
        let alone = asked.is_some_and(|v| v.alone);
        Ok(VersionsView {
            execution: view.execution.clone(),
            repo: REPO.into(),
            path: FILE.into(),
            request: asked.map(|v| v.request.clone()),
            left: version_of(left),
            right: version_of(right),
            can_choose: open,
            can_say: open && !alone,
            can_unite: open && alone,
            choice: asked.and_then(|v| v.choice.clone()),
        })
    }

    fn settle_versions(
        &self,
        task: &TaskId,
        request: &RequestId,
        action: &VersionAction,
    ) -> ClientResult<Option<MarkedFile>> {
        let mut state = self.lock();
        let team = state.team_of(task)?;
        let versions = team.view.iter_mut().flat_map(|view| &mut view.versions);
        let mut found = versions.filter(|v| v.request == *request);
        let found = found.next().ok_or_else(|| refused("unknown_versions"))?;
        if !found.open {
            return Err(refused("unknown_request"));
        }
        let choice = match action {
            VersionAction::Left => VersionChoice::Left,
            VersionAction::Right => VersionChoice::Right,
            VersionAction::Say { .. } if found.alone => return Err(refused("nobody_to_tell")),
            VersionAction::Say { text } if text.trim().is_empty() => {
                return Err(refused("empty_message"));
            }
            VersionAction::Say { text } => VersionChoice::Say { text: text.clone() },
            _ if !found.alone => return Err(refused("supervisor_unites")),
            VersionAction::Unite => {
                team.opened = true;
                let file = format!("C:/Users/demo/HoneyPot/united/{FILE}");
                return Ok(Some(MarkedFile { file: file.into() }));
            }
            VersionAction::United if !team.opened => return Err(refused("nothing_to_unite")),
            // The first time, they forgot some marks.
            VersionAction::United if !std::mem::replace(&mut team.checked, true) => {
                return Err(refused("versions_not_united"));
            }
            VersionAction::United => VersionChoice::United {
                blob: "demo".into(),
            },
        };
        found.open = false;
        found.choice = Some(choice);
        found.chosen_at = Some(Timestamp::now());
        // Alone, the last file settled ends the work.
        let alone = found.alone;
        let run = team.view.as_ref().map(|view| view.execution.clone());
        if let Some(view) = &mut team.view {
            view.over |= alone;
            // It asked: with the answer, it unites the versions.
            let leads = view.agents.iter_mut().filter(|m| m.leads && !alone);
            leads.for_each(story::works_again);
        }
        remote::note(&mut state.answers, request, run.as_ref(), &Answer::Retry);
        state.team_task_is(match alone {
            true => ExecutionStatus::WaitingReview,
            false => ExecutionStatus::Running,
        });
        drop(state);
        if !alone {
            self.after_versions();
        }
        Ok(None)
    }
}

impl State {
    /// The request is about two versions of a file.
    pub(super) fn is_versions(&self, request: &RequestId) -> bool {
        let view = self.team.as_ref().and_then(|team| team.view.as_ref());
        view.is_some_and(|view| view.versions.iter().any(|v| v.request == *request))
    }
}

#[cfg(test)]
mod tests;
