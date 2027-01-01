//! The sheet of the projects of the demo: `honeypot` has a bit of everything, the others start
//! empty.

use std::collections::HashMap;

use honeypot_core::project_conversation::{
    Card, CardAction, CardState, ConversationView, ProjectConversation, TaskNews,
};
use honeypot_core::project_memory::{Fact, FactProposal, ProjectMemory, SharedFile};
use honeypot_core::project_overview::{NextWork, ProjectOverview, RepoGlance, WeekShare};
use honeypot_core::pull_request::{
    FailedTest, FollowedPull, PastPull, ProjectPulls, PullEnd, PullFix, PullRemark, PullRequest,
    PullReview, PullRules, PullTests,
};
use honeypot_core::repeat::{
    ProjectRepeats, Repeat, RepeatDraft, RepeatTime, RepeatTrouble, RepeatView, Rhythm,
};
use honeypot_core::{ChatId, HarnessKind, KanbanColumn, MessageDelivery, ProjectId, TaskId};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::board::BIG_TASK;
use super::{MockClient, mock_ago};
use crate::board::NewTask;
use crate::config::ConfigClient;
use crate::project_sheet::{ProjectSheetClient, SheetChange, SheetChanged};
use crate::{
    BoardClient, ChatDetail, ClientError, ClientResult, LaunchOptions, NewChat, ServiceClient,
    TranscriptEntry, TranscriptItem,
};

/// The chats that are the conversation of a project: not in the list of the chats.
const TALK: &str = "talk-";
const TALK_OF_HONEYPOT: &str = "talk-honeypot";

#[derive(Debug, Clone, Default)]
struct Sheet {
    memory: ProjectMemory,
    /// To undo.
    refused: Vec<FactProposal>,
    pulls: ProjectPulls,
    repeats: Vec<RepeatView>,
    talk: ConversationView,
}

pub(super) struct Demo {
    sheets: HashMap<ProjectId, Sheet>,
    resume_on_reset: bool,
    next: u32,
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.replace('_', " "),
    }
}

pub(super) fn is_talk(chat: &ChatId) -> bool {
    chat.as_str().starts_with(TALK)
}

fn fact(id: &str, text: &str, author: Option<&str>, days: i64) -> Fact {
    Fact {
        id: id.into(),
        text: text.into(),
        author: author.map(str::to_owned),
        at: Some(mock_ago(days * 24 * 3600)),
    }
}

fn proposal(id: &str, text: &str, task: &str, title: &str, minutes: i64) -> FactProposal {
    FactProposal {
        id: id.into(),
        text: text.into(),
        author: "dev".into(),
        at: mock_ago(minutes * 60),
        task: Some(TaskId::from(task)),
        task_title: title.into(),
        refused: false,
    }
}

fn sample_memory() -> ProjectMemory {
    ProjectMemory {
        facts: vec![
            fact(
                "f1",
                "Lancer les tests de l'interface depuis son propre dossier, pas depuis src.",
                Some("dev"),
                12,
            ),
            fact(
                "f2",
                "Les textes visibles existent toujours en français et en anglais.",
                None,
                30,
            ),
            fact(
                "f3",
                "Le journal d'une tâche ne se réécrit jamais : on ajoute une ligne à la fin.",
                Some("analyste"),
                45,
            ),
        ],
        proposals: vec![
            proposal(
                "p1",
                "Le premier build après un changement de branche prend 8 minutes.",
                "t-perf",
                "Accélérer le chargement du kanban",
                50,
            ),
            proposal(
                "p2",
                "Les tests de quota échouent si l'horloge du PC est en retard.",
                "t-quota",
                "Quota Claude dans la barre",
                130,
            ),
        ],
        files: vec![
            SharedFile {
                name: "charte-graphique.pdf".into(),
                size: 2_400_000,
            },
            SharedFile {
                name: "vocabulaire.md".into(),
                size: 3_200,
            },
        ],
    }
}

fn pull(number: u64, branch: &str, tests: PullTests) -> PullRequest {
    PullRequest {
        number,
        url: format!("https://github.com/acme/honeypot/pull/{number}"),
        branch: branch.into(),
        target: "main".into(),
        head: format!("{number}aaaaaa"),
        tests,
        ..PullRequest::default()
    }
}

/// The pull requests of [`BIG_TASK`]: one open, two that are over.
fn sample_trace() -> ProjectPulls {
    let big = |number: u64, branch: &str, title: &str| {
        let pull = PullRequest {
            title: title.into(),
            ..pull(number, branch, PullTests::Passed)
        };
        FollowedPull::new(TaskId::from(BIG_TASK), title.into(), pull)
    };
    let lots = big(124, "lot-6", "Lot 6 : écran des comptes");
    let over = |pull: FollowedPull, end, hours: i64| {
        PastPull::new(&pull, Some(end), mock_ago(hours * 3600))
    };
    let first = over(
        big(119, "lot-4", "Lot 4 : lecture des quotas"),
        PullEnd::Merged,
        20,
    );
    let dropped = over(
        big(116, "lot-3", "Lot 3 : premier essai"),
        PullEnd::Closed,
        50,
    );
    ProjectPulls {
        pulls: vec![lots],
        past: vec![first, dropped],
        read_at: Some(mock_ago(2 * 60)),
        ..ProjectPulls::default()
    }
}

fn sample_pulls() -> ProjectPulls {
    let failing = PullTests::Failed {
        failed: vec![FailedTest {
            name: "tests (windows)".into(),
            url: None,
        }],
    };
    let remark = |id: &str, author: &str, text: &str, line, trusted| PullRemark {
        id: id.into(),
        author: author.into(),
        text: text.into(),
        file: Some("src/projections/cache.rs".into()),
        line: Some(line),
        trusted,
    };
    let mut remarks = FollowedPull::new(
        TaskId::from("t-cache"),
        "Vider le cache des projections".into(),
        pull(118, "hp/cache", PullTests::Passed),
    );
    remarks.pull.review = PullReview::ChangesRequested;
    remarks.pull.remarks = vec![
        remark(
            "r1",
            "camille-r",
            "Il manque un test quand le cache est déjà vide.",
            42,
            true,
        ),
        remark(
            "r2",
            "passant",
            "Le nom de la fonction pourrait être plus court.",
            61,
            false,
        ),
    ];
    let mut repaired = FollowedPull::new(
        TaskId::from("t-quota"),
        "Quota Claude dans la barre".into(),
        pull(121, "hp/quota", failing),
    );
    repaired.tries = 1;
    repaired.fix = Some(PullFix {
        since: mock_ago(6 * 60),
        head: repaired.pull.head.clone(),
    });
    let quiet = FollowedPull::new(
        TaskId::from("t-azure"),
        "Import des tickets Azure DevOps".into(),
        pull(115, "hp/azure", PullTests::Passed),
    );
    ProjectPulls {
        rules: PullRules {
            fix_tests: true,
            fix_remarks: false,
        },
        pulls: vec![remarks, repaired, quiet],
        read_at: Some(mock_ago(2 * 60)),
        ..ProjectPulls::default()
    }
}

fn next_of(time: &RepeatTime) -> Option<Timestamp> {
    time.next_after(Timestamp::now(), &TimeZone::system())
}

fn repeat(id: &str, title: &str, orchestration: &str, rhythm: Rhythm, hour: i8) -> RepeatView {
    let time = RepeatTime {
        rhythm,
        hour,
        minute: 0,
    };
    RepeatView {
        repeat: Repeat {
            id: id.into(),
            draft: RepeatDraft {
                title: title.into(),
                description: String::new(),
                success_criteria: Vec::new(),
                orchestration: orchestration.into(),
                time,
            },
            paused: false,
            next: next_of(&time).unwrap_or_else(Timestamp::now),
            last_task: None,
            last_at: None,
            trouble: None,
            failures: 0,
        },
        last: None,
    }
}

fn sample_repeats() -> Vec<RepeatView> {
    let mut libraries = repeat(
        "r1",
        "Mettre à jour les bibliothèques",
        "feature-standard",
        Rhythm::Week { day: 1 },
        9,
    );
    libraries.repeat.last_task = Some(TaskId::from("t-libs"));
    libraries.repeat.last_at = Some(mock_ago(5 * 24 * 3600));
    libraries.last = Some(KanbanColumn::Done);
    let mut alerts = repeat(
        "r2",
        "Lire les erreurs de la nuit",
        "agent:analyste",
        Rhythm::Weekday,
        7,
    );
    alerts.repeat.last_task = Some(TaskId::from("t-schema"));
    alerts.repeat.last_at = Some(mock_ago(24 * 3600));
    alerts.last = Some(KanbanColumn::ToReview);
    alerts.repeat.trouble = Some(RepeatTrouble::StillOpen);
    let mut guide = repeat(
        "r3",
        "Relire le guide de démarrage",
        "agent:analyste",
        Rhythm::Month { day: 1 },
        10,
    );
    guide.repeat.paused = true;
    vec![libraries, alerts, guide]
}

fn sample_talk() -> ConversationView {
    let card = |id: &str, minutes: i64, action| Card {
        id: id.into(),
        at: mock_ago(minutes * 60),
        action,
        state: CardState::Waiting,
    };
    ConversationView {
        conversation: ProjectConversation {
            chat: Some(ChatId::from(TALK_OF_HONEYPOT)),
            started_at: Some(mock_ago(60 * 60)),
            cards: vec![
                card(
                    "c1",
                    38,
                    CardAction::Message {
                        task: TaskId::from("t-perf"),
                        task_title: "Accélérer le chargement du kanban".into(),
                        text: "Mesurer aussi l'ouverture du Tableau.".into(),
                    },
                ),
                card(
                    "c2",
                    37,
                    CardAction::NewTask {
                        title: "Mettre à jour le guide de démarrage".into(),
                        description: "Le guide montre encore l'ancien Tableau.".into(),
                        success_criteria: vec!["Chaque image du guide est à jour.".into()],
                    },
                ),
            ],
        },
        news: vec![TaskNews {
            task: TaskId::from("t-schema"),
            title: "Schéma JSON des orchestrations".into(),
            column: KanbanColumn::ToReview,
            at: mock_ago(12 * 60),
        }],
    }
}

/// The chats of the demo, and the one behind the conversation of `honeypot`.
pub(super) fn with_talk(mut chats: Vec<ChatDetail>) -> Vec<ChatDetail> {
    if let Some(mut talk) = chats.first().cloned() {
        talk.summary.id = ChatId::from(TALK_OF_HONEYPOT);
        talk.entries = sample_words();
        talk.waiting = Vec::new();
        talk.writing = None;
        talk.changed = Vec::new();
        chats.push(talk);
    }
    chats
}

fn sample_words() -> Vec<TranscriptEntry> {
    let entry = |seq, minutes: i64, item| TranscriptEntry {
        seq,
        ts: mock_ago(minutes * 60),
        item,
    };
    let asked = "Le Tableau met trop de temps à s'ouvrir. Et il faudrait mettre le guide de \
                 démarrage à jour.";
    let answer = "Je vois deux sujets. Le premier concerne une tâche déjà ouverte. Le second \
                  demande une nouvelle tâche.";
    vec![
        entry(
            1,
            40,
            TranscriptItem::HumanMessage {
                id: "m1".into(),
                text: asked.into(),
                attachments: Vec::new(),
                delivery: MessageDelivery::Immediate,
                delivered: true,
                from: honeypot_core::Actor::Human,
            },
        ),
        entry(
            2,
            39,
            TranscriptItem::AgentMessage {
                text: answer.into(),
            },
        ),
        entry(3, 36, TranscriptItem::TurnCompleted),
    ]
}

impl Demo {
    pub(super) fn new() -> Self {
        let honeypot = Sheet {
            memory: sample_memory(),
            refused: Vec::new(),
            pulls: sample_pulls(),
            repeats: sample_repeats(),
            talk: sample_talk(),
        };
        Self {
            sheets: HashMap::from([
                (ProjectId::from("honeypot"), honeypot),
                (
                    ProjectId::from("inwink-front"),
                    Sheet {
                        pulls: sample_trace(),
                        ..Sheet::default()
                    },
                ),
            ]),
            resume_on_reset: true,
            next: 1,
        }
    }

    fn sheet(&mut self, project: &ProjectId) -> &mut Sheet {
        self.sheets.entry(project.clone()).or_default()
    }

    fn id(&mut self) -> String {
        self.next += 1;
        format!("new-{}", self.next)
    }

    fn repeat(&mut self, project: &ProjectId, id: &str) -> ClientResult<&mut RepeatView> {
        let mut all = self.sheet(project).repeats.iter_mut();
        all.find(|r| r.repeat.id == id)
            .ok_or_else(|| refused("unknown_repeat"))
    }

    fn change(&mut self, project: &ProjectId, change: SheetChange) -> ClientResult<()> {
        let id = self.id();
        if let SheetChange::ResumeOnReset(on) = change {
            self.resume_on_reset = on;
            return Ok(());
        }
        let sheet = self.sheet(project);
        let memory = &mut sheet.memory;
        let kept = |text: &str| {
            let text = text.trim();
            (!text.is_empty())
                .then(|| text.to_owned())
                .ok_or_else(|| refused("empty_fact"))
        };
        match change {
            SheetChange::AddFact(text) => memory.facts.push(Fact {
                id,
                text: kept(&text)?,
                author: None,
                at: Some(Timestamp::now()),
            }),
            SheetChange::EditFact { id, text } => {
                let text = kept(&text)?;
                let fact = memory.facts.iter_mut().find(|f| f.id == id);
                fact.ok_or_else(|| refused("unknown_fact"))?.text = text;
            }
            SheetChange::RemoveFact(id) => memory.facts.retain(|f| f.id != id),
            SheetChange::KeepProposal { id, text } => {
                let at = memory.proposals.iter().position(|p| p.id == id);
                let known = memory
                    .proposals
                    .remove(at.ok_or_else(|| refused("unknown_fact"))?);
                memory.facts.push(Fact {
                    id: known.id,
                    text: text.unwrap_or(known.text),
                    author: Some(known.author),
                    at: Some(Timestamp::now()),
                });
            }
            SheetChange::RefuseProposal(id) => {
                let at = memory.proposals.iter().position(|p| p.id == id);
                let at = at.ok_or_else(|| refused("unknown_fact"))?;
                sheet.refused.push(memory.proposals.remove(at));
            }
            SheetChange::RestoreProposal(id) => {
                let at = sheet.refused.iter().position(|p| p.id == id);
                let at = at.ok_or_else(|| refused("unknown_fact"))?;
                memory.proposals.push(sheet.refused.remove(at));
            }
            SheetChange::AddFile { name, bytes } => {
                if memory.files.iter().any(|f| f.name == name) {
                    return Err(refused("shared_file_exists"));
                }
                let size = bytes.len() as u64;
                memory.files.push(SharedFile { name, size });
            }
            SheetChange::RemoveFile(name) => memory.files.retain(|f| f.name != name),
            SheetChange::RefreshPulls => sheet.pulls.read_at = Some(Timestamp::now()),
            SheetChange::SetPullRules(rules) => sheet.pulls.rules = rules,
            SheetChange::RepairPull { url } => {
                let pull = sheet.pulls.pulls.iter_mut().find(|p| p.pull.url == url);
                let pull = pull.ok_or_else(|| refused("unknown_pull"))?;
                pull.fix = Some(PullFix {
                    since: Timestamp::now(),
                    head: pull.pull.head.clone(),
                });
            }
            SheetChange::AddRepeat(draft) => {
                let next = next_of(&draft.time).ok_or_else(|| refused("invalid_repeat_time"))?;
                let time = draft.time;
                let mut made = repeat(&id, &draft.title, "", time.rhythm, time.hour);
                made.repeat.draft = draft;
                made.repeat.next = next;
                sheet.repeats.push(made);
            }
            SheetChange::EditRepeat { id, draft } => {
                let next = next_of(&draft.time).ok_or_else(|| refused("invalid_repeat_time"))?;
                let one = self.repeat(project, &id)?;
                (one.repeat.draft, one.repeat.next) = (draft, next);
            }
            SheetChange::RemoveRepeat(id) => sheet.repeats.retain(|r| r.repeat.id != id),
            SheetChange::PauseRepeat { id, paused } => {
                self.repeat(project, &id)?.repeat.paused = paused;
            }
            SheetChange::DismissCard(id) => self.answer(project, &id, CardState::Dismissed)?,
            SheetChange::ForgetConversation => sheet.talk = ConversationView::default(),
            // Those make a task: [`MockClient::change_sheet`].
            SheetChange::AcceptCard { .. } | SheetChange::StartRepeat(_) => {}
            SheetChange::ResumeOnReset(_) => {}
        }
        Ok(())
    }

    fn answer(&mut self, project: &ProjectId, id: &str, state: CardState) -> ClientResult<()> {
        let cards = &mut self.sheet(project).talk.conversation.cards;
        let card = cards.iter_mut().find(|c| c.id == id);
        card.ok_or_else(|| refused("unknown_card"))?.state = state;
        Ok(())
    }
}

impl MockClient {
    fn demo_task(
        &self,
        project: &ProjectId,
        title: String,
        description: String,
        launch: Option<String>,
    ) -> ClientResult<TaskId> {
        let task = self.add_task(NewTask {
            title,
            description,
            links: vec![project.clone()].into(),
            ticket_url: None,
        })?;
        if let Some(orchestration) = launch {
            let options = LaunchOptions {
                orchestration,
                ..LaunchOptions::default()
            };
            self.start_execution(&task, options)?;
        }
        Ok(task)
    }

    fn demo_accept(
        &self,
        project: &ProjectId,
        id: &str,
        launch: Option<String>,
    ) -> ClientResult<TaskId> {
        let action = {
            let mut s = self.lock();
            let cards = &s.sheets.sheet(project).talk.conversation.cards;
            let card = cards.iter().find(|c| c.id == id);
            card.ok_or_else(|| refused("unknown_card"))?.action.clone()
        };
        let done_in = match action {
            CardAction::NewTask {
                title, description, ..
            } => self.demo_task(project, title, description, launch)?,
            CardAction::Message { task, .. } => task,
        };
        let state = CardState::Accepted {
            done_in: done_in.clone(),
        };
        self.lock().sheets.answer(project, id, state)?;
        Ok(done_in)
    }

    fn demo_start(&self, project: &ProjectId, id: &str) -> ClientResult<TaskId> {
        let draft = {
            let mut s = self.lock();
            let one = s.sheets.repeat(project, id)?;
            if one.last.is_some_and(|c| c != KanbanColumn::Done) {
                return Err(refused("repeat_still_open"));
            }
            one.repeat.draft.clone()
        };
        let launch = Some(draft.orchestration);
        let task = self.demo_task(project, draft.title, draft.description, launch)?;
        let mut s = self.lock();
        let one = s.sheets.repeat(project, id)?;
        one.repeat.last_task = Some(task.clone());
        one.repeat.last_at = Some(Timestamp::now());
        one.last = Some(KanbanColumn::InProgress);
        Ok(task)
    }
}

impl ProjectSheetClient for MockClient {
    fn project_overview(&self, project: &ProjectId) -> ClientResult<ProjectOverview> {
        let file = self.project_config(project).ok();
        let full = project.as_str() == "honeypot";
        let repos = file
            .iter()
            .flat_map(|f| &f.config.repos)
            .map(|r| RepoGlance {
                name: r.name.clone(),
                path: r.path.clone(),
                branch: Some("main".into()),
                host: Some("github.com".into()),
            });
        let share = |harness, percent| WeekShare { harness, percent };
        let mut s = self.lock();
        let repeats = s.sheets.sheet(project).repeats.iter();
        let next = repeats
            .filter(|r| !r.repeat.paused)
            .min_by_key(|r| r.repeat.next)
            .map(|r| NextWork {
                title: r.repeat.draft.title.clone(),
                at: r.repeat.next,
                task: None,
            });
        Ok(ProjectOverview {
            description: file.as_ref().and_then(|f| f.config.description.clone()),
            repos: repos.collect(),
            week: match full {
                true => vec![
                    share(HarnessKind::Claude, 62),
                    share(HarnessKind::Codex, 18),
                ],
                false => Vec::new(),
            },
            next,
        })
    }

    fn project_memory(&self, project: &ProjectId) -> ClientResult<ProjectMemory> {
        Ok(self.lock().sheets.sheet(project).memory.clone())
    }

    fn project_pulls(&self, project: &ProjectId) -> ClientResult<ProjectPulls> {
        Ok(self.lock().sheets.sheet(project).pulls.clone())
    }

    fn project_repeats(&self, project: &ProjectId) -> ClientResult<ProjectRepeats> {
        let mut s = self.lock();
        let mut repeats = s.sheets.sheet(project).repeats.clone();
        repeats.sort_by_key(|r| (r.repeat.paused, r.repeat.next));
        Ok(ProjectRepeats {
            repeats,
            resume_on_reset: s.sheets.resume_on_reset,
        })
    }

    fn project_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        Ok(self.lock().sheets.sheet(project).talk.clone())
    }

    fn open_conversation(&self, project: &ProjectId) -> ClientResult<ConversationView> {
        let known = self.project_conversation(project)?;
        if known.conversation.chat.is_some() {
            return Ok(known);
        }
        let made = self.demo_create_chat(project, NewChat::default())?;
        let mut s = self.lock();
        let id = ChatId::from(format!("{TALK}{made}"));
        if let Some(chat) = s.chats.iter_mut().find(|c| c.summary.id == made) {
            chat.summary.id = id.clone();
        }
        let talk = &mut s.sheets.sheet(project).talk;
        talk.conversation.chat = Some(id);
        talk.conversation.started_at = Some(Timestamp::now());
        let opened = talk.clone();
        s.changed();
        Ok(opened)
    }

    fn change_sheet(&self, project: &ProjectId, change: SheetChange) -> ClientResult<SheetChanged> {
        let task = match change {
            SheetChange::AcceptCard { id, launch } => Some(self.demo_accept(project, &id, launch)?),
            SheetChange::StartRepeat(id) => Some(self.demo_start(project, &id)?),
            other => {
                self.lock().sheets.change(project, other)?;
                None
            }
        };
        self.lock().changed();
        Ok(SheetChanged {
            task,
            launch_error: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_of_the_demo_makes_its_task_once() {
        let client = MockClient::new();
        let project = ProjectId::from("honeypot");
        let accept = SheetChange::AcceptCard {
            id: "c2".into(),
            launch: None,
        };
        let made = client.change_sheet(&project, accept).unwrap();
        let card = client.board_task(&made.task.clone().unwrap()).unwrap();
        assert_eq!(card.title, "Mettre à jour le guide de démarrage");
        let talk = client.project_conversation(&project).unwrap();
        let done_in = made.task.unwrap();
        assert_eq!(
            talk.conversation.cards[1].state,
            CardState::Accepted { done_in }
        );
    }

    #[test]
    fn a_refused_fact_comes_back() {
        let client = MockClient::new();
        let project = ProjectId::from("honeypot");
        let waiting = || client.project_memory(&project).unwrap().proposals.len();
        let change = |c| client.change_sheet(&project, c).unwrap();
        change(SheetChange::RefuseProposal("p1".into()));
        assert_eq!(waiting(), 1);
        change(SheetChange::RestoreProposal("p1".into()));
        assert_eq!(waiting(), 2);
    }

    #[test]
    fn the_conversation_is_not_one_of_the_chats() {
        let client = MockClient::new();
        let other = ProjectId::from("api");
        let talk = client.open_conversation(&other).unwrap();
        let chat = talk.conversation.chat.unwrap();
        assert!(client.chat(&chat).is_ok());
        let listed = client.chats(&other).unwrap();
        assert!(listed.iter().all(|c| !is_talk(&c.id)), "{listed:?}");
    }
}
