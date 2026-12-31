//! The actions of the page: files, projects, who does the work, launch and schedule.

use std::sync::Arc;

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::agent_review;
use crate::screens::description::{self, Incoming, LinkIn};
use crate::screens::launch;
use crate::screens::launch_checks::{self, Start, Subject};
use crate::screens::link_picker;
use crate::screens::new_task;
use crate::screens::pickers::{self, Place};
use crate::screens::points;
use honeypot_client::board::BoardTask;
use honeypot_client::*;

pub(super) fn receive(
    shell: &mut Shell,
    files: Vec<Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(task) = shell.prepare.task.clone() {
        let (images, others): (Vec<_>, Vec<_>) = files.into_iter().partition(Incoming::is_image);
        description::attach(shell, &task, images, LinkIn::Prepare, window, cx);
        description::attach(shell, &task, others, LinkIn::Nothing, window, cx);
    }
}

pub(super) fn set_links(
    shell: &mut Shell,
    links: Links,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.prepare.notice = None;
    if let Some(task) = shell.prepare.task.clone() {
        shell.call_to(
            shell.machine_of(&task),
            window,
            cx,
            move |client| client.link_task(&task, links),
            |_, (), _, _| {},
        );
    }
}

pub(super) fn pick(shell: &mut Shell, id: String, _: &mut Window, _: &mut Context<Shell>) {
    crate::prefs::set_last_recipe(&id);
    shell.prepare.launcher = Some(id);
}

/// Who does the work: the choice made here, else the one the task already names.
pub(super) fn launcher(shell: &Shell, task: &BoardTask) -> Option<String> {
    let known = shell
        .store
        .task(&task.id)
        .map(|card| card.orchestration.clone());
    let wanted = shell.prepare.launcher.clone().or(known);
    pickers::chosen(shell.store.at(&task.id), &task.projects, wanted.as_deref())
}

pub(super) fn repos(shell: &Shell, task: &BoardTask) -> Vec<String> {
    launch::repos_of(shell.store.at(&task.id), &task.projects)
}

/// What the launch button would start.
pub(super) fn subject(shell: &Shell, task: &BoardTask) -> Option<Subject> {
    let st = &shell.prepare;
    Subject::new(
        Place::Prepare,
        Some(&task.id),
        shell.machine_of(&task.id),
        &task.projects,
        launcher(shell, task).as_deref(),
        st.engine.as_ref().and_then(|e| e.harness),
        st.mode,
        launch::repos_kept(&repos(shell, task), &st.without),
    )
}

/// The checks of the launch let it through.
pub(super) fn may_launch(shell: &Shell, task: &BoardTask) -> bool {
    let subject = subject(shell, task);
    launch_checks::may_start(shell, subject.as_ref()).is_some()
}

/// What a launch needs, or `None` with the reason on the page.
fn options(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<(LaunchOptions, Start)> {
    // Created and launched a moment ago: its run is on its way.
    if new_task::is_launching(shell, &task.id) {
        return None;
    }
    if task.projects.is_empty() {
        shell.prepare.notice = Some("ui.new.need_project");
        link_picker::open(shell, Place::Prepare, window, cx);
        return None;
    }
    let Some(orchestration) = launcher(shell, task) else {
        shell.prepare.notice = Some("ui.new.need_agent");
        return None;
    };
    let subject = subject(shell, task);
    let Some(start) = launch_checks::may_start(shell, subject.as_ref()) else {
        shell.prepare.notice = Some("ui.launch_checks.blocked");
        return None;
    };
    let all = repos(shell, task);
    let st = &shell.prepare;
    let project = task.projects.first();
    let review = agent_review::launch_answer(shell, Place::Prepare, project, st.agent_review);
    let options = LaunchOptions {
        orchestration,
        points: points::included(shell, &task.id),
        mode: st.mode,
        repos: launch::repos_kept(&all, &st.without),
        engine: st.engine.as_ref().and_then(|e| e.choice(cx)),
        end: start.end.clone(),
        code: start.code(),
        agent_review: review,
        chat: None,
    };
    Some((options, start))
}

pub(super) fn launch(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    cx.notify();
    if shell.prepare.starting {
        return;
    }
    let Some((options, start)) = options(shell, task, window, cx) else {
        return;
    };
    let st = &mut shell.prepare;
    st.starting = true;
    st.notice = None;
    // The last keys go first: the agents read them.
    st.save_timer = None;
    let typed = st.fields(cx);
    let change = st.saved.change_to(&typed);
    shell.store.error = None;
    let (sent, id) = (task.id.clone(), task.id.clone());
    description::spawn_on(
        Arc::clone(&shell.store.at(&id).client),
        window,
        cx,
        move |client| {
            start.leave(client, || {
                if let Some(change) = change {
                    client.change_task(&sent, change)?;
                }
                client.start_execution(&sent, options)
            })
        },
        move |shell, result, window, cx| {
            shell.prepare.starting = false;
            match result {
                Ok(_) => {
                    if shell.prepare.task.as_ref() == Some(&id) {
                        shell.prepare.saved = typed;
                    }
                    shell.checks.done();
                    shell.store.refresh();
                    if shell.cockpit.selected.as_ref() == Some(&id) {
                        shell.open_task(&id, window, cx);
                    }
                }
                Err(error) => shell.store.error = Some(error.into()),
            }
            cx.notify();
        },
    );
}

pub(super) fn plan(
    shell: &mut Shell,
    task: &BoardTask,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let at = shell.prepare.when.read(cx).value().trim().to_owned();
    if !at.is_empty() {
        plan_at(shell, task, at, window, cx);
    }
    cx.notify();
}

pub(super) fn plan_at(
    shell: &mut Shell,
    task: &BoardTask,
    at: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    cx.notify();
    let Some((options, start)) = options(shell, task, window, cx) else {
        return;
    };
    if options.engine.is_some() {
        shell.prepare.notice = Some("ui.launch.schedule_defaults");
        return;
    }
    let id = task.id.clone();
    shell.call_to(
        shell.machine_of(&id),
        window,
        cx,
        move |client| start.leave(client, || client.schedule_task(&id, &at, options)),
        |shell, (), window, cx| {
            shell.checks.done();
            let when = shell.prepare.when.clone();
            when.update(cx, |i, cx| i.set_value("", window, cx));
        },
    );
}
