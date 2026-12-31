//! The projects, and the sheet of one, by the rules of the sheet of the PC
//! (`honeypot_view::project_sheet`).

use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, ProjectSummary};
use honeypot_core::project_memory::{Fact, FactProposal};
use honeypot_core::pull_request::{FollowedPull, ProjectPulls, PullRemark};
use honeypot_core::repeat::{RepeatView, Rhythm};
use honeypot_core::{ProjectId, ProjectTree};
use honeypot_i18n::{tr, trf, trn};
use honeypot_view::project_sheet::overview::{Waits, overview, repo_words, week_words};
use honeypot_view::project_sheet::pulls::{
    Sign, can_repair, failed_names, open_words, remark_place, signs, trouble,
};
use honeypot_view::project_sheet::rhythm::{
    Every, last_words, trouble_words, when_words, write_clock,
};
use honeypot_view::project_sheet::{Sheet, place, signed, size_words};
use honeypot_view::viewmodel::{TagKind, day_words, scheduled_when};

use super::board::Read;
use super::logbook::or_nothing;
use crate::caller::{Pc, is_name};
use crate::dto::{
    EveryKind, FactLine, MemoryPage, PlannedPage, ProjectMove, ProjectOnce, ProjectPage,
    ProjectRepo, ProjectRow, ProjectWait, ProjectWaitKind, PullRemarkView, PullSign, PullTone,
    PullView, PullsPage, RepeatFields, RepeatLine, SharedFileLine,
};
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The remarks shown on a card; the others are on the site.
const REMARKS: usize = 4;

pub(super) fn known(pc: &Pc<'_>, id: &ProjectId) -> Answer<ProjectSummary> {
    let known = pc.projects()?.into_iter().find(|p| p.id == *id);
    known.ok_or_else(Refusal::not_found)
}

fn chat_waits(pc: &Pc<'_>, project: &ProjectId) -> Answer<bool> {
    match pc.chat_activity(project) {
        Ok(chats) => Ok(chats.iter().any(|chat| chat.waiting)),
        Err(error @ (ClientError::Unavailable(_) | ClientError::Unauthorized)) => Err(error.into()),
        // One project whose folder is gone must not hide the others.
        Err(_) => Ok(false),
    }
}

fn group_of(tree: &ProjectTree, project: &ProjectId) -> Option<String> {
    let group = tree.placed.get(project)?;
    tree.name(group).map(|_| place(tree, project))
}

pub(crate) fn list(pc: &Pc<'_>) -> Answer<Vec<ProjectRow>> {
    let read = Read::of(pc)?;
    let scene = read.scene(pc);
    let board = scene.board(None);
    let tree = or_nothing(pc.project_tree())?;
    // Nobody talks in any of them: they are not asked one by one.
    let talk = pc.chats_waiting()? > 0;
    let rows = pc.projects()?.into_iter().map(|project| {
        let mine = |task: &BoardTask| task.projects.contains(&project.id);
        let waits = board.your_turn.iter().filter(|row| mine(&row.task)).count();
        Ok(ProjectRow {
            name: project.label(),
            place: group_of(&tree, &project.id),
            detail: match board.open_in(&project.id) {
                0 => tr("ui.board.title.none"),
                open => trn("ui.board.title.open", open),
            },
            waits: (waits > 0).then(|| trn("ui.sheet.waits", waits)),
            chat_waits: talk && chat_waits(pc, &project.id)?,
            id: project.id.to_string(),
        })
    });
    rows.collect()
}

pub(crate) fn view(pc: &Pc<'_>, id: &ProjectId) -> Answer<ProjectPage> {
    let project = known(pc, id)?;
    let read = Read::of(pc)?;
    let scene = read.scene(pc);
    let sheet = Sheet {
        overview: Some(or_nothing(pc.project_overview(id))?),
        memory: Some(or_nothing(pc.project_memory(id))?),
        pulls: Some(or_nothing(pc.project_pulls(id))?),
        ..Sheet::default()
    };
    let shown = overview(&scene, id, &sheet);
    let about = sheet.overview.as_ref().cloned().unwrap_or_default();
    Ok(ProjectPage {
        name: project.label(),
        place: group_of(&or_nothing(pc.project_tree())?, id),
        chat_waits: chat_waits(pc, id)?,
        facts: sheet.to_check().count() as u32,
        pulls: sheet.pulls.as_ref().map_or(0, ProjectPulls::waiting) as u32,
        waits_title: shown.waits_title(),
        moves_title: shown.moves_title(),
        more_waits: (shown.more_waits > 0).then(|| trn("ui.sheet.waits.more", shown.more_waits)),
        others: shown.others,
        waits: shown.waits.into_iter().map(wait_view).collect(),
        moves: (shown.moves.into_iter())
            .map(|moves| ProjectMove {
                task: moves.task.to_string(),
                title: moves.title,
                text: without_folders(&moves.text),
            })
            .collect(),
        repos: (about.repos.iter())
            .map(|repo| ProjectRepo {
                name: repo.name.clone(),
                text: repo_words(repo),
            })
            .collect(),
        week: week_words(&about),
        next: about.next.map(|next| ProjectOnce {
            task: next.task.map(|task| task.to_string()),
            title: next.title,
            when: scheduled_when(next.at),
        }),
        description: (about.description)
            .filter(|text| !text.trim().is_empty())
            .map(|text| without_folders(&text)),
        id: id.to_string(),
    })
}

fn wait_view(wait: Waits) -> ProjectWait {
    match wait {
        Waits::Task {
            task, title, text, ..
        } => ProjectWait {
            kind: ProjectWaitKind::Task,
            task: Some(task.to_string()),
            title,
            text: without_folders(&text),
        },
        Waits::Pull { title, text } => ProjectWait {
            kind: ProjectWaitKind::Pull,
            task: None,
            title,
            text,
        },
        Waits::Facts(count) => ProjectWait {
            kind: ProjectWaitKind::Facts,
            task: None,
            title: trn("ui.sheet.waits.facts.title", count),
            text: tr("ui.sheet.waits.facts.text"),
        },
    }
}

pub(crate) fn memory(pc: &Pc<'_>, id: &ProjectId) -> Answer<MemoryPage> {
    known(pc, id)?;
    let memory = or_nothing(pc.project_memory(id))?;
    let waiting: Vec<&FactProposal> = memory.proposals.iter().filter(|p| !p.refused).collect();
    // The words of the human come back as they are: they can be changed and saved.
    let fact = |fact: &Fact| FactLine {
        id: fact.id.clone(),
        text: fact.text.clone(),
        by: signed(fact.author.as_deref(), fact.at, pc.now),
    };
    Ok(MemoryPage {
        to_check: (!waiting.is_empty()).then(|| trn("ui.sheet.memory.to_check", waiting.len())),
        proposals: waiting.into_iter().map(proposal).collect(),
        facts: memory.facts.iter().map(fact).collect(),
        files: (memory.files.iter())
            .map(|file| SharedFileLine {
                name: file.name.clone(),
                size: size_words(file.size),
            })
            .collect(),
    })
}

fn proposal(proposal: &FactProposal) -> FactLine {
    let who = ("who", proposal.author.clone());
    FactLine {
        id: proposal.id.clone(),
        text: proposal.text.clone(),
        by: if proposal.task_title.is_empty() {
            trf("ui.sheet.memory.learned_alone", &[who])
        } else {
            let task = ("task", proposal.task_title.clone());
            trf("ui.sheet.memory.learned", &[who, task])
        },
    }
}

pub(crate) fn pulls(pc: &Pc<'_>, id: &ProjectId) -> Answer<PullsPage> {
    known(pc, id)?;
    let all = or_nothing(pc.project_pulls(id))?;
    Ok(PullsPage {
        title: match all.pulls.len() {
            0 => tr("ui.sheet.pulls.none"),
            n => trn("ui.sheet.pulls", n),
        },
        read: all.read_at.map(|at| {
            let when = day_words(at, pc.now);
            trf("ui.sheet.pulls.read", &[("when", when)])
        }),
        error: (all.error.as_ref()).map(|why| {
            let why = without_folders(why);
            trf("ui.sheet.pulls.error", &[("why", why)])
        }),
        pulls: (all.pulls.iter())
            .map(|pull| pull_view(pull, pull.waits_for_user(all.rules)))
            .collect(),
        fix_tests: all.rules.fix_tests,
        fix_remarks: all.rules.fix_remarks,
    })
}

fn pull_view(pull: &FollowedPull, yours: bool) -> PullView {
    let about = &pull.pull;
    let new: Vec<&PullRemark> = match yours {
        true => pull.new_remarks().collect(),
        false => Vec::new(),
    };
    let more = new.len().saturating_sub(REMARKS);
    PullView {
        link: about.url.starts_with("https://").then(|| about.url.clone()),
        url: about.url.clone(),
        open: open_words(pull),
        task: pull.task.to_string(),
        title: pull.task_title.clone(),
        route: format!("#{}  {} → {}", about.number, about.branch, about.target),
        signs: signs(pull).into_iter().map(sign_view).collect(),
        yours,
        trouble: yours.then(|| trouble(pull)).flatten(),
        failed: yours
            .then(|| failed_names(pull))
            .flatten()
            .map(|names| trf("ui.sheet.pull.failed_names", &[("names", names)])),
        remarks: new.into_iter().take(REMARKS).map(remark_view).collect(),
        more: (more > 0).then(|| trn("ui.sheet.pull.more_remarks", more)),
        can_repair: yours && can_repair(pull),
    }
}

fn sign_view(sign: Sign) -> PullSign {
    PullSign {
        text: sign.text,
        tone: match sign.kind {
            TagKind::Ok => PullTone::Good,
            TagKind::Bad => PullTone::Bad,
            TagKind::Run => PullTone::Going,
            TagKind::Info | TagKind::Wait => PullTone::Plain,
        },
    }
}

fn remark_view(remark: &PullRemark) -> PullRemarkView {
    PullRemarkView {
        author: remark.author.clone(),
        place: remark_place(remark),
        text: remark.text.clone(),
        stranger: (!remark.trusted).then(|| tr("ui.sheet.pull.stranger")),
    }
}

pub(crate) fn planned(pc: &Pc<'_>, id: &ProjectId) -> Answer<PlannedPage> {
    known(pc, id)?;
    let all = or_nothing(pc.project_repeats(id))?;
    let mut once: Vec<BoardTask> = pc.board()?;
    once.retain(|task| {
        task.projects.contains(id) && task.closed_at.is_none() && task.scheduled.is_some()
    });
    once.sort_by_key(|task| task.scheduled.as_ref().map(|planned| planned.at));
    Ok(PlannedPage {
        repeats: all.repeats.iter().map(repeat_line).collect(),
        once: (once.into_iter())
            .filter_map(|task| {
                Some(ProjectOnce {
                    when: scheduled_when(task.scheduled?.at),
                    task: Some(task.id.to_string()),
                    title: task.title,
                })
            })
            .collect(),
        resume_on_reset: all.resume_on_reset,
    })
}

fn repeat_line(view: &RepeatView) -> RepeatLine {
    let repeat = &view.repeat;
    let (draft, time) = (&repeat.draft, &repeat.draft.time);
    let (trouble, broken) = trouble_words(repeat).unzip();
    let last_task = repeat.last_task.as_ref().map(ToString::to_string);
    RepeatLine {
        id: repeat.id.clone(),
        fields: RepeatFields {
            title: draft.title.clone(),
            description: draft.description.clone(),
            runner: draft.orchestration.clone(),
            every: match Every::of(time.rhythm) {
                Every::Day => EveryKind::Day,
                Every::Weekday => EveryKind::Weekday,
                Every::Week => EveryKind::Week,
                Every::Month => EveryKind::Month,
            },
            day: match time.rhythm {
                Rhythm::Week { day } | Rhythm::Month { day } => day,
                Rhythm::Day | Rhythm::Weekday => 1,
            },
            time: write_clock(time.hour, time.minute),
        },
        when: when_words(repeat),
        last: last_words(view),
        // Deleted since: nothing to open.
        last_task: last_task.filter(|task| view.last.is_some() && is_name(task)),
        trouble: trouble.map(|text| without_folders(&text)),
        broken: broken == Some(true),
        paused: repeat.paused,
    }
}
