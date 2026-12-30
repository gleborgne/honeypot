//! The conversation of a task, as blocks, and a message to it.

use std::collections::HashMap;

use honeypot_client::board::{RunAgents, TaskThread};
use honeypot_client::{AgentSession, LiveSession, OutgoingMessage};
use honeypot_core::projection::ProposalResolution;
use honeypot_core::{Actor, AgentRef, TaskId};
use honeypot_i18n::tr;
use honeypot_view::thread::{Block, agent_title, blocks, find_agent};

use super::agents::place;
use super::board::{card, row_of};
use crate::caller::{Pc, is_name};
use crate::dto::{ImageLink, MessageBody, ProposalState, ThreadBlock, ThreadView, UnreadView};
use crate::images;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The latest blocks a phone is given.
const BLOCKS: usize = 100;

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<ThreadView> {
    let thread = pc.thread(id)?;
    let runs = pc.task_agents(id)?;
    let mut stops = Stops::default();
    let shown = blocks(&thread, &runs, pc.now)
        .into_iter()
        .filter_map(|block| {
            let mut shown = phone_block(&runs, block)?;
            if let ThreadBlock::Mine {
                unread: Some(unread),
                ..
            } = &mut shown
            {
                unread.can_send_now = stops.can(pc, unread);
            }
            Some(shown)
        })
        .collect();
    let (mut blocks, cut) = latest(shown);
    if blocks.iter().any(|b| matches!(b, ThreadBlock::Ask { .. })) {
        let read = super::board::Read::of(pc)?;
        let scene = read.scene(pc);
        let board = scene.board(None);
        for block in &mut blocks {
            if let ThreadBlock::Ask { request, text, .. } = block
                && let Some(decision) = scene
                    .inbox
                    .iter()
                    .find(|asked| asked.id.as_str() == request)
                && let Some(card) = card(pc, decision, board.find(&decision.task))
            {
                *text = card.sentence;
            }
        }
    }
    let (busy, accepts_images) = listener(pc, &thread, &runs);
    Ok(ThreadView {
        blocks,
        cut,
        can_write: thread.can_write(),
        accepts_images,
        busy,
    })
}

/// Which agents can stop their turn to read a message, asked once for each run.
#[derive(Default)]
struct Stops(HashMap<String, Vec<AgentSession>>);

impl Stops {
    fn can(&mut self, pc: &Pc<'_>, unread: &UnreadView) -> bool {
        let Some(place) = &unread.agent else {
            return false;
        };
        let read = || pc.sessions(&place.execution.as_str().into());
        let sessions =
            (self.0.entry(place.execution.clone())).or_insert_with(|| read().unwrap_or_default());
        let mut sessions = sessions.iter();
        sessions.any(|s| s.agent == place.agent && s.conversation.controls.stop_turn)
    }
}

/// Whether the agent that reads the messages works now, and reads pictures. Without a session to
/// say it, the service decides when the message comes.
pub(super) fn listener(pc: &Pc<'_>, thread: &TaskThread, runs: &[RunAgents]) -> (bool, bool) {
    let live = thread.recipient.as_ref().and_then(|to| session(pc, to));
    match live {
        Some(live) => (live.busy, live.accepts_images),
        None => (
            (thread.recipient.as_ref())
                .and_then(|to| find_agent(runs, to))
                .is_some_and(|agent| agent.status == honeypot_core::AgentRunStatus::Running),
            thread.can_write(),
        ),
    }
}

fn session(pc: &Pc<'_>, agent: &AgentRef) -> Option<LiveSession> {
    let sessions = pc.sessions(&agent.execution).ok()?;
    sessions.into_iter().find(|s| s.agent == agent.agent)?.live
}

/// The last blocks, and whether older ones were left out.
pub(super) fn latest(mut blocks: Vec<ThreadBlock>) -> (Vec<ThreadBlock>, bool) {
    let old = blocks.len().saturating_sub(BLOCKS);
    blocks.drain(..old);
    (blocks, old > 0)
}

/// What waits is asked in the words of its own screen: the prompt of an agent may be a whole
/// command, or a summary that leaves out what blocks.
pub(super) fn as_asked(pc: &Pc<'_>, mut block: ThreadBlock) -> Answer<ThreadBlock> {
    if let ThreadBlock::Ask { request, text, .. } = &mut block
        && let Some(decision) = (pc.inbox()?.iter()).find(|asked| asked.id.as_str() == request)
        && let Some(card) = card(pc, decision, row_of(pc, &decision.task)?.as_ref())
    {
        *text = card.sentence;
    }
    Ok(block)
}

fn phone_block(runs: &[RunAgents], block: Block) -> Option<ThreadBlock> {
    // An agent that is not in the list has no page.
    let page = |agent: &AgentRef| find_agent(runs, agent).map(|_| place(agent));
    let theirs = |id, author, agent, stamp, text| ThreadBlock::Theirs {
        id,
        author,
        agent,
        stamp,
        text,
        images: Vec::new(),
    };
    Some(match block {
        Block::Event { id, text, alert } => ThreadBlock::Event {
            id,
            text: without_folders(&text),
            alert,
        },
        Block::Human {
            id,
            text,
            stamp,
            files,
            execution,
            waiting,
            to,
            message,
        } => {
            let unread = to.as_ref().and_then(page).zip(message).filter(|_| waiting);
            let unread = unread.map(|(agent, message)| UnreadView {
                message,
                agent: Some(agent),
                text: text.clone(),
                can_send_now: false,
            });
            let shown = |file: &str| is_name(file) && images::is_picture(file);
            let (pictures, others): (Vec<_>, Vec<_>) =
                files.iter().map(|file| &file.file).partition(|f| shown(f));
            // A file that is not a picture stays on the PC: its name says that it was there.
            let names = others.into_iter().map(|file| without_folders(file));
            let text = std::iter::once(text).chain(names).collect::<Vec<_>>();
            ThreadBlock::Mine {
                id,
                stamp,
                text: text.join("\n\n"),
                images: (execution.iter())
                    .flat_map(|run| {
                        let files = pictures.iter();
                        files.map(move |file| images::link("execution", run.as_str(), file))
                    })
                    .collect::<Vec<ImageLink>>(),
                waiting,
                unread,
            }
        }
        Block::Concierge { id, text, stamp } => {
            theirs(id, tr("ui.thread.concierge"), None, stamp, text)
        }
        Block::Agent {
            id,
            from,
            text,
            stamp,
        } => theirs(id, agent_title(runs, &from), page(&from), stamp, text),
        Block::Update {
            id,
            from,
            label,
            text,
            stamp,
            ..
        } => {
            let author = format!("{} · {label}", agent_title(runs, &from));
            theirs(id, author, page(&from), stamp, text)
        }
        Block::Document {
            id, name, title, ..
        } => {
            if !is_name(&name) {
                return None;
            }
            ThreadBlock::Document { id, name, title }
        }
        // The answer is given on the screen of the request, which knows its risks.
        Block::Ask {
            id,
            request,
            prompt,
            ..
        } => ThreadBlock::Ask {
            id,
            request: request.to_string(),
            text: without_folders(&prompt),
            command: None,
            choices: Vec::new(),
        },
        Block::Answered {
            id,
            prompt,
            answer,
            by,
            stamp,
            ..
        } => ThreadBlock::Answered {
            id,
            question: without_folders(&prompt),
            answer,
            by: match by {
                Actor::Concierge => tr("ui.thread.concierge"),
                _ => tr("ui.thread.you"),
            },
            stamp,
        },
        Block::Proposal {
            id,
            proposal,
            title,
            resolution,
            accepted_as,
        } => ThreadBlock::Proposal {
            id,
            proposal: proposal.to_string(),
            title,
            state: match resolution {
                ProposalResolution::Open => ProposalState::Open,
                ProposalResolution::Accepted => ProposalState::Accepted,
                ProposalResolution::Dismissed => ProposalState::Dismissed,
            },
            task: accepted_as.map(|task| task.to_string()),
        },
    })
}

pub(crate) fn write(pc: &Pc<'_>, id: &TaskId, body: MessageBody) -> Answer<()> {
    let message = message(body)?;
    pc.write_to_task_from(&pc.device, id, message)?;
    Ok(())
}

/// What the human wrote, its pictures checked.
pub(super) fn message(body: MessageBody) -> Answer<OutgoingMessage> {
    let images = images::read(body.images)?;
    if body.text.trim().is_empty() && images.is_empty() {
        return Err(Refusal::new(
            axum::http::StatusCode::BAD_REQUEST,
            "words_needed",
        ));
    }
    Ok(OutgoingMessage {
        text: body.text,
        images,
        hold: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_blocks_go_to_the_phone() {
        let block = |n: usize| ThreadBlock::Event {
            id: n.to_string(),
            text: String::new(),
            alert: false,
        };
        let (shown, cut) = latest((0..BLOCKS + 2).map(block).collect());
        assert!(cut && shown.len() == BLOCKS && shown[0] == block(2));
        let (shown, cut) = latest(vec![block(0)]);
        assert!(!cut && shown.len() == 1);
    }

    #[test]
    fn the_question_of_a_gate_does_not_tell_the_folders_of_the_pc() {
        let pc = honeypot_client::mock::MockClient::new().with_folders(vec!["/srv/data".into()]);
        let _pc = crate::paths::hide_here(std::sync::Arc::new(pc));
        let prompt = "Read /srv/data/tasks/t/plan.md, which changes /api/v1/users".to_owned();
        let kept = "Read plan.md, which changes /api/v1/users";
        let ask = Block::Ask {
            id: "1".into(),
            request: "r".into(),
            ask: None,
            prompt: prompt.clone(),
            options: Vec::new(),
            from: None,
            held: None,
        };
        let Some(ThreadBlock::Ask { text, .. }) = phone_block(&[], ask) else {
            panic!("an ask")
        };
        assert_eq!(text, kept);
        let answered = Block::Answered {
            id: "1".into(),
            prompt,
            answer: "Yes".into(),
            by: Actor::Human,
            source: None,
            stamp: String::new(),
        };
        let Some(ThreadBlock::Answered { question, .. }) = phone_block(&[], answered) else {
            panic!("an answer")
        };
        assert_eq!(question, kept);
    }
}
