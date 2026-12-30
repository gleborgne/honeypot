//! The agents of a task, and the page of one of them: what it was asked, what it did, what it
//! says. The words are those of the thread of the PC.

use std::time::Instant;

use honeypot_client::board::{RunAgents, TaskThread};
use honeypot_client::{AgentTranscript, ClientError};
use honeypot_core::{AgentRef, RequestId, TaskId};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::board::{Row, Scene, agent_words};
use honeypot_view::thread::{
    AgentRow, AgentState, Outcome, ToolLine, Verb, Work, add_reviewer, agent_groups, agent_title,
    failures, find_agent, stamp, talk, tell_agents, tools_title,
};
use honeypot_view::viewmodel::ImageRef;

use super::conversation::session_view;
use super::logbook::Known;
use super::thread::message;
use super::{chat, labelled};
use crate::caller::{Pc, is_name};
use crate::dto::{
    AgentPageView, AgentPlace, CrewKind, CrewRow, CrewSection, CrewState, ImageLink, MessageBody,
    ThreadBlock, ThreadView, ToolKind, ToolState, ToolView, UnreadView,
};
use crate::images;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The latest actions of one block.
const ACTIONS: usize = 40;
/// A command may be a whole script.
const WHAT_CHARS: usize = 300;

pub(crate) fn named(execution: &str, agent: String) -> AgentRef {
    AgentRef {
        execution: execution.into(),
        agent,
    }
}

pub(super) fn place(agent: &AgentRef) -> AgentPlace {
    AgentPlace {
        execution: agent.execution.to_string(),
        agent: agent.agent.clone(),
    }
}

pub(super) fn crew(known: &Known, row: &Row, scene: &Scene<'_>) -> Vec<CrewSection> {
    let mut groups = agent_groups(&known.runs, &known.thread, scene.now);
    tell_agents(&mut groups, &agent_words(row, scene));
    add_reviewer(&mut groups, &row.task, scene.now);
    let rows: Vec<AgentRow> = groups.into_iter().flat_map(|group| group.rows).collect();
    let section = |kind, key| {
        let of_kind = rows.iter().filter(|row| kind_of(row.state) == kind);
        CrewSection {
            kind,
            title: tr(key),
            agents: of_kind.map(crew_row).collect(),
        }
    };
    let mut sections = vec![
        section(CrewKind::Working, "mobile_gateway.crew.working"),
        section(CrewKind::Waiting, "mobile_gateway.crew.waiting"),
        section(CrewKind::Over, "mobile_gateway.crew.over"),
    ];
    sections.retain(|section| !section.agents.is_empty());
    // Who waits for the human comes before who goes on alone.
    for section in &mut sections {
        (section.agents).sort_by_key(|agent| agent.state != CrewState::Asks);
    }
    sections
}

fn kind_of(state: AgentState) -> CrewKind {
    match state {
        AgentState::Asks | AgentState::Working => CrewKind::Working,
        AgentState::Asleep | AgentState::Queued => CrewKind::Waiting,
        AgentState::Done | AgentState::Failed | AgentState::Cut => CrewKind::Over,
    }
}

fn crew_row(row: &AgentRow) -> CrewRow {
    CrewRow {
        place: (!row.reviewer).then(|| place(&row.agent)),
        name: row.title.clone(),
        state: match row.state {
            AgentState::Asks => CrewState::Asks,
            AgentState::Working => CrewState::Working,
            AgentState::Asleep => CrewState::Asleep,
            AgentState::Queued => CrewState::Queued,
            AgentState::Done => CrewState::Done,
            AgentState::Failed => CrewState::Failed,
            AgentState::Cut => CrewState::Cut,
        },
        line: without_folders(&row.line),
        when: row.age.clone(),
        circles: row.circles,
    }
}

pub(crate) fn view(
    pc: &Pc<'_>,
    id: &TaskId,
    agent: &AgentRef,
    full: bool,
) -> Answer<(AgentPageView, String)> {
    let start = Instant::now();
    let runs = pc.task_agents(id)?;
    find_agent(&runs, agent).ok_or_else(Refusal::not_found)?;
    let checked = Instant::now();
    let result = if full {
        pc.transcript(&agent.execution, &agent.agent)
    } else {
        match pc.recent_transcript(&agent.execution, &agent.agent, 30) {
            // An older service may not understand the window.
            Err(ClientError::BadResponse(_)) => pc.transcript(&agent.execution, &agent.agent),
            result => result,
        }
    };
    let loaded = Instant::now();
    let read = match result {
        Ok(read) => Some(read),
        // It has not started yet.
        Err(ClientError::NotFound(_)) => None,
        Err(error) => return Err(error.into()),
    };
    let session = read.as_ref().map(|read| {
        let busy = read.live.is_some_and(|live| live.busy);
        session_view(&read.conversation, busy)
    });
    let thread = match read {
        Some(read) => thread(pc, &runs, agent, &read)?,
        None => ThreadView {
            blocks: Vec::new(),
            cut: false,
            can_write: false,
            accepts_images: false,
            busy: false,
        },
    };
    // Task-specific alerts and the rest of the crew arrive with the deferred task view.
    let row = agent_groups(&runs, &TaskThread::default(), pc.now)
        .into_iter()
        .flat_map(|group| group.rows)
        .find(|row| row.agent == *agent)
        .ok_or_else(Refusal::not_found)?;
    let page = AgentPageView {
        agent: crew_row(&row),
        crew: Vec::new(),
        circles: None,
        session: session.unwrap_or_default(),
        thread,
    };
    let timing = format!(
        "membership;dur={:.2}, transcript;dur={:.2}, projection;dur={:.2}",
        (checked - start).as_secs_f64() * 1000.,
        (loaded - checked).as_secs_f64() * 1000.,
        loaded.elapsed().as_secs_f64() * 1000.
    );
    Ok((page, timing))
}

fn thread(
    pc: &Pc<'_>,
    runs: &[RunAgents],
    agent: &AgentRef,
    read: &AgentTranscript,
) -> Answer<ThreadView> {
    let live = read.live.as_ref();
    let busy = live.is_some_and(|live| live.busy);
    // Its folders are not known here: `without_folders` cuts the paths.
    let talk = talk(&read.entries, &[], busy);
    let turns = talk.turns.into_iter();
    let read_by_it =
        turns.flat_map(|turn| turn.ask.into_iter().chain(turn.steps).chain(turn.answer));
    let scribe = Scribe {
        pc,
        runs,
        agent,
        can_send_now: read.conversation.controls.stop_turn,
    };
    let mut blocks = Vec::new();
    for (works, waiting) in [
        (read_by_it.collect::<Vec<_>>(), false),
        (talk.waiting, true),
    ] {
        for work in works {
            blocks.extend(scribe.block(work, waiting)?);
        }
    }
    let cut = read.has_older;
    Ok(ThreadView {
        blocks,
        cut,
        // One that has finished takes its conversation up again, as on the PC. Without a session to
        // say whether it reads pictures, the service decides when the message comes.
        can_write: true,
        accepts_images: live.is_none_or(|live| live.accepts_images),
        busy,
    })
}

struct Scribe<'a> {
    pc: &'a Pc<'a>,
    runs: &'a [RunAgents],
    agent: &'a AgentRef,
    /// It can stop its turn to read a message.
    can_send_now: bool,
}

impl Scribe<'_> {
    /// `waiting`: the agent has not read it yet.
    fn block(&self, work: Work, waiting: bool) -> Answer<Option<ThreadBlock>> {
        let (id, now) = (work.seq().to_string(), self.pc.now);
        let event = |id, text: String, alert| ThreadBlock::Event {
            id,
            text: without_folders(&text),
            alert,
        };
        let says = |id, author, at, text, images| ThreadBlock::Theirs {
            id,
            author,
            agent: None,
            stamp: at,
            text,
            images,
        };
        let me = || agent_title(self.runs, self.agent);
        Ok(Some(match work {
            Work::Order { at, text, from, .. } => ThreadBlock::Order {
                id,
                title: match &from {
                    Some(from) => trf(
                        "mobile_gateway.agent.order_from",
                        &[("name", agent_title(self.runs, from))],
                    ),
                    None => tr("mobile_gateway.agent.order"),
                },
                agent: from
                    .filter(|from| find_agent(self.runs, from).is_some())
                    .map(|from| place(&from)),
                stamp: stamp(at, now),
                text,
            },
            Work::Human {
                at,
                text,
                images,
                concierge: true,
                ..
            } => says(
                id,
                tr("ui.thread.concierge"),
                stamp(at, now),
                text,
                self.links(&images),
            ),
            Work::Human {
                at,
                id: message,
                text,
                images,
                ..
            } => ThreadBlock::Mine {
                id,
                stamp: stamp(at, now),
                unread: waiting.then(|| UnreadView {
                    message,
                    agent: None,
                    text: text.clone(),
                    can_send_now: self.can_send_now,
                }),
                text,
                images: self.links(&images),
                waiting,
            },
            Work::Said { at, text, .. } => says(id, me(), stamp(at, now), text, Vec::new()),
            // Those of the steps are shown again with the answer: once is enough.
            Work::Drawn { again: true, .. } => return Ok(None),
            Work::Drawn { at, images, .. } => {
                let links = self.links(&images);
                if links.is_empty() {
                    return Ok(None);
                }
                let id = format!("{id}-pictures");
                says(id, me(), stamp(at, now), String::new(), links)
            }
            Work::Tools { lines, .. } => work_block(id, &lines),
            Work::Permission {
                request,
                text,
                allowed,
                ..
            } => return self.permission(id, &request, &text, allowed).map(Some),
            Work::Error { text, .. } => event(id, text, true),
            Work::Background { line, .. } => event(id, line.title(), false),
            Work::Note { note, .. } => event(id, note.text(), false),
        }))
    }

    fn permission(
        &self,
        id: String,
        request: &RequestId,
        text: &str,
        allowed: Option<bool>,
    ) -> Answer<ThreadBlock> {
        let text = without_folders(text);
        let event = |id, text| ThreadBlock::Event {
            id,
            text,
            alert: false,
        };
        let Some(allowed) = allowed else {
            let Some(decision) = self
                .pc
                .inbox()?
                .into_iter()
                .find(|asked| asked.id == *request)
            else {
                return Ok(event(id, tr("mobile_gateway.chat.no_longer_asks")));
            };
            let ask = ThreadBlock::Ask {
                id,
                request: request.to_string(),
                text: super::board::card(self.pc, &decision, None)
                    .map(|card| card.sentence)
                    .unwrap_or_else(|| tr("mobile_gateway.agent.asks")),
                command: None,
                choices: Vec::new(),
            };
            return Ok(ask);
        };
        Ok(event(id, labelled(&chat::answer_words(allowed), &text)))
    }

    fn links(&self, images: &[ImageRef]) -> Vec<ImageLink> {
        let files = images.iter().map(|image| &image.file);
        files
            .filter(|file| is_name(file) && images::is_picture(file))
            .map(|file| images::link("execution", self.agent.execution.as_str(), file))
            .collect()
    }
}

fn work_block(id: String, lines: &[ToolLine]) -> ThreadBlock {
    let old = lines.len().saturating_sub(ACTIONS);
    let failed = failures(lines);
    ThreadBlock::Work {
        id,
        title: tools_title(lines),
        failed: (failed > 0).then(|| trn("mobile_gateway.agent.failed", failed)),
        lines: lines[old..].iter().map(tool_view).collect(),
        cut: old > 0,
    }
}

fn tool_view(line: &ToolLine) -> ToolView {
    let what = without_folders(&line.what);
    ToolView {
        kind: match line.verb {
            Verb::Read => ToolKind::Read,
            Verb::Search => ToolKind::Search,
            Verb::Write => ToolKind::Write,
            Verb::Run => ToolKind::Run,
            Verb::Web => ToolKind::Web,
            Verb::Use => ToolKind::Use,
        },
        verb: line.verb.text(),
        what: match what.char_indices().nth(WHAT_CHARS) {
            Some((end, _)) => format!("{}…", &what[..end]),
            None => what,
        },
        note: line.note(),
        state: match line.outcome {
            Outcome::Pending => ToolState::Pending,
            Outcome::Done => ToolState::Done,
            Outcome::Failed => ToolState::Failed,
        },
    }
}

pub(crate) fn write(pc: &Pc<'_>, id: &TaskId, agent: &AgentRef, body: MessageBody) -> Answer<()> {
    // A phone names no agent of its own: only those of the task.
    find_agent(&pc.task_agents(id)?, agent).ok_or_else(Refusal::not_found)?;
    let message = message(body)?;
    pc.send_message(&agent.execution, &agent.agent, message)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::board::BoardClient;
    use honeypot_client::mock::MockClient;
    use honeypot_core::answered::DeviceRef;

    #[test]
    fn opening_checks_membership_before_the_only_transcript_read() {
        let client = MockClient::new();
        let task = TaskId::from("t-vague");
        let runs = client.task_agents(&task).expect("agents");
        let run = runs
            .iter()
            .find(|run| run.agents.iter().any(|a| a.id == "lot-6"))
            .expect("run");
        let agent = named(run.execution.as_str(), "lot-6".into());
        let phone = DeviceRef {
            id: "p".into(),
            name: "Phone".into(),
        };
        let pc = Pc::new(&client, &|| Ok(()), phone);
        view(&pc, &task, &agent, false).expect("agent page");
        assert_eq!(pc.reads.get(), 2);
        assert!(view(&pc, &TaskId::from("t-dates"), &agent, false).is_err());
        assert_eq!(pc.reads.get(), 3);
    }
}
