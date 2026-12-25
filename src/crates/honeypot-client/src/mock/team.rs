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
use super::{MockClient, State, exec_id, mock_ago};
use crate::board::TaskAgent;
use crate::team::{TeamAnswer, TeamClient, WhichVersions};
use crate::{ClientError, ClientResult, TaskCard};

const TASK: &str = "t-intervenants";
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

/// The mockups of the team, and what they do not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MockTeam {
    /// The plan is ready: three agents?
    Proposal,
    /// Two agents at work, one that finished, a file in two copies.
    Working,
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
            "team" => Self::Working,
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
            Self::Working | Self::NoTeam => ExecutionStatus::Running,
            Self::Proposal | Self::Over => ExecutionStatus::WaitingReview,
            _ => ExecutionStatus::WaitingAnswer,
        }
    }

    fn has_versions(self) -> bool {
        matches!(self, Self::TwoVersions | Self::Alone)
    }
}

pub(super) struct Demo {
    proposal: Option<TeamProposal>,
    view: Option<TeamView>,
    /// The file to unite was opened, then found with its marks once.
    opened: bool,
    checked: bool,
}

impl Demo {
    fn of(case: MockTeam) -> Self {
        let team = !matches!(case, MockTeam::Proposal | MockTeam::NoTeam);
        Self {
            proposal: (case == MockTeam::Proposal).then(proposal),
            view: team.then(|| view(case)),
            opened: false,
            checked: false,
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

    fn member(&mut self, agent: &str) -> ClientResult<&mut TeamMember> {
        let agents = self.view.iter_mut().flat_map(|view| &mut view.agents);
        let mut found = agents.filter(|m| m.id == agent);
        found
            .next()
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
        title: "Page des intervenants".into(),
        supervisor: on("opus"),
        parts: vec![
            part(
                "Écran",
                "sonnet",
                &[
                    (2, "Écran"),
                    (3, "Recherche"),
                    (5, "Fiche d'un intervenant"),
                ],
                &[FILE, "src/Card.tsx"],
            ),
            part("Service", "sonnet", &[(1, "Service")], &["api/speakers.cs"]),
            part("Textes", "haiku", &[(4, "Textes")], &["fr.json", "en.json"]),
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
                agents: vec![SCREEN.into(), SERVICE.into()],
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
    /// The agents of the card, when it is the one of the team.
    pub(super) fn team_agents(&self, card: &TaskCard) -> Option<Vec<TaskAgent>> {
        self.team.as_ref()?.agents(card)
    }

    fn team_of(&mut self, task: &TaskId) -> ClientResult<&mut Demo> {
        let demo = self.team.as_mut().filter(|_| is_story(task));
        demo.ok_or_else(|| ClientError::NotFound("team".into()))
    }

    /// The task goes on, or waits for the human.
    fn team_task_is(&mut self, status: ExecutionStatus) {
        let cards = self.tasks.iter_mut();
        cards
            .filter(|card| is_story(&card.id))
            .for_each(|card| card.status = Some(status));
        self.changed();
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
        if answer.version.is_some_and(|seen| seen != offered.version) {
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
        Ok(exec_id(TASK))
    }

    fn team(&self, task: &TaskId, _: Option<&ExecutionId>) -> ClientResult<Option<TeamView>> {
        let mut state = self.lock();
        Ok(state.team_of(task).ok().and_then(|t| t.view.clone()))
    }

    fn choose_for_agent(
        &self,
        task: &TaskId,
        _: &ExecutionId,
        agent: &str,
        choice: TeamChoice,
    ) -> ClientResult<()> {
        let mut state = self.lock();
        let team = state.team_of(task)?;
        let member = team.member(agent)?;
        let leads = member.leads;
        let down = member.down.as_mut();
        let down = down.filter(|down| down.choices.contains(&choice));
        choose(
            down.ok_or_else(|| refused("agent_not_down"))?,
            choice,
            Timestamp::now(),
        );
        if choice == TeamChoice::Restart {
            member.status = AgentRunStatus::Running;
            if let Some(last) = member.spans.last_mut() {
                last.to = Some(Timestamp::now());
            }
            member.spans.push(LaneSpan {
                state: LaneState::Working,
                from: Timestamp::now(),
                to: None,
            });
        }
        if let Some(view) = &mut team.view {
            view.without_supervisor |= leads && choice == TeamChoice::WithoutIt;
        }
        state.team_task_is(ExecutionStatus::Running);
        Ok(())
    }

    fn restart_supervisor(&self, task: &TaskId, execution: &ExecutionId) -> ClientResult<()> {
        self.choose_for_agent(task, execution, LEAD, TeamChoice::Restart)
    }

    fn versions(&self, task: &TaskId, which: &WhichVersions) -> ClientResult<VersionsView> {
        let mut state = self.lock();
        let view = state.team_of(task)?.view.as_ref();
        let view = view.ok_or_else(|| refused("no_team"))?;
        let asked = match which {
            WhichVersions::Request(id) => {
                let found = view.versions.iter().find(|v| v.request == *id);
                Some(found.ok_or_else(|| refused("unknown_versions"))?)
            }
            WhichVersions::Shared { path, .. } if path == FILE => None,
            WhichVersions::Shared { .. } => return Err(refused("unknown_versions")),
        };
        let open = asked.is_some_and(|v| v.open);
        let alone = asked.is_some_and(|v| v.alone);
        Ok(VersionsView {
            execution: exec_id(TASK),
            repo: REPO.into(),
            path: FILE.into(),
            request: asked.map(|v| v.request.clone()),
            left: side(
                SCREEN,
                "Écran",
                "Filtre la liste avec la recherche",
                SCREEN_TEXT,
                &[(2, 4), (6, 6)],
            ),
            right: side(
                SERVICE,
                "Service",
                "Trie la liste par nom",
                SERVICE_TEXT,
                &[(2, 4), (7, 7)],
            ),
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
        if let Some(view) = &mut team.view {
            view.over |= alone;
        }
        state.team_task_is(match alone {
            true => ExecutionStatus::WaitingReview,
            false => ExecutionStatus::Running,
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServiceClient;
    use crate::board::BoardClient;
    use crate::team::PartModel;

    fn story() -> TaskId {
        TASK.into()
    }

    #[test]
    fn every_scene_has_its_task() {
        let scenes = [
            ("team-proposal", false),
            ("team", true),
            ("team-failed", true),
            ("team-supervisor", true),
            ("team-versions", true),
            ("team-alone", true),
            ("team-over", true),
            ("team-none", false),
        ];
        for (name, team) in scenes {
            let case = MockTeam::of_screen(name).expect(name);
            let client = MockClient::new().with_team(case);
            let view = client.team(&story(), None).unwrap();
            assert_eq!(view.is_some(), team, "{name}");
            let offered = client.team_proposal(&story()).unwrap();
            let glance = client.board_task(&story()).unwrap().glance;
            assert_eq!(
                glance.team_offered,
                offered.map(|o| o.parts.len() as u32),
                "{name}"
            );
            let runs = client.task_agents(&story()).unwrap();
            assert_eq!(runs[0].agents.len(), if team { 4 } else { 1 }, "{name}");
        }
        assert_eq!(MockTeam::of_screen("team-nope"), None);
        // The other demos have no team.
        let other = MockClient::new();
        assert_eq!(other.team(&story(), None).unwrap(), None);
    }

    #[test]
    fn a_team_starts_with_the_models_that_were_picked() {
        let client = MockClient::new().with_team(MockTeam::Proposal);
        let answer = TeamAnswer {
            start: true,
            version: Some(1),
            parts: vec![PartModel {
                id: "1".into(),
                model: "opus".into(),
            }],
        };
        client.answer_team(&story(), &answer).unwrap();
        let view = client.team(&story(), None).unwrap().unwrap();
        assert_eq!(view.agents[2].agent.model.as_deref(), Some("opus"));
        assert_eq!(client.team_proposal(&story()).unwrap(), None);
        let again = client.answer_team(&story(), &answer).unwrap_err();
        assert_eq!(again, refused("no_team_proposal"));
    }

    #[test]
    fn an_agent_that_failed_is_settled_once() {
        let client = MockClient::new().with_team(MockTeam::Failed);
        let run = exec_id(TASK);
        let choose = |choice| client.choose_for_agent(&story(), &run, SERVICE, choice);
        choose(TeamChoice::LetSupervisor).unwrap();
        assert_eq!(
            choose(TeamChoice::Restart).unwrap_err(),
            refused("agent_not_down")
        );
        let stopped = MockClient::new().with_team(MockTeam::SupervisorStopped);
        stopped.restart_supervisor(&story(), &run).unwrap();
        let view = stopped.team(&story(), None).unwrap().unwrap();
        assert_eq!(view.agents[0].status, AgentRunStatus::Running);
        let cards = stopped.kanban().unwrap();
        assert_eq!(cards[0].status, Some(ExecutionStatus::Running));
    }

    #[test]
    fn the_human_unites_only_when_nobody_leads() {
        let request = RequestId::from(VERSIONS);
        let which = WhichVersions::Request(request.clone());
        let client = MockClient::new().with_team(MockTeam::TwoVersions);
        let settle = |action| client.settle_versions(&story(), &request, &action);
        assert!(client.versions(&story(), &which).unwrap().can_say);
        assert_eq!(
            settle(VersionAction::Unite).unwrap_err(),
            refused("supervisor_unites")
        );
        settle(VersionAction::Left).unwrap();
        let view = client.versions(&story(), &which).unwrap();
        assert!(!view.can_choose);
        assert_eq!(view.choice, Some(VersionChoice::Left));

        let client = MockClient::new().with_team(MockTeam::Alone);
        let settle = |action| client.settle_versions(&story(), &request, &action);
        assert!(client.versions(&story(), &which).unwrap().can_unite);
        let early = settle(VersionAction::United).unwrap_err();
        assert_eq!(early, refused("nothing_to_unite"));
        assert!(settle(VersionAction::Unite).unwrap().is_some());
        let marks = settle(VersionAction::United).unwrap_err();
        assert_eq!(marks, refused("versions_not_united"));
        assert_eq!(settle(VersionAction::United).unwrap(), None);
        assert!(client.team(&story(), None).unwrap().unwrap().over);
    }
}
