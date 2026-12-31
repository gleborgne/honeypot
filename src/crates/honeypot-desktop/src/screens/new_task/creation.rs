//! From what was written to a task: its name and its files. Its run is for [`launching`].

use super::created::News;
use super::launching::NewLaunch;
use super::*;
use crate::screens::launch_checks::Start;
use honeypot_client::board::NewTask;
use honeypot_view::task_title::title_of;

/// What the creation did. The task exists whatever happens next.
pub(crate) struct Outcome {
    pub task: TaskId,
    /// `(file, reason key)` of those that did not go through.
    pub failed: Vec<(String, &'static str)>,
}

/// `project`: the main one, whose folder keeps the files. Also what the small note window
/// creates its tasks with. Blocks: call it off the UI thread.
pub(crate) fn create(
    client: &dyn ServiceClient,
    new: NewTask,
    project: Option<ProjectId>,
    files: Vec<(String, Incoming)>,
) -> ClientResult<Outcome> {
    let project = project.unwrap_or_else(|| ProjectId::from(api::NO_PROJECT));
    let written = new.description.clone();
    let mut text = written.clone();
    let task = client.add_task(new)?;
    let mut failed = Vec::new();
    let mut renamed = Vec::new();
    for (name, file) in files {
        match description::upload(client, &project, &task, &name, file) {
            Ok(stored) if stored == name => {}
            Ok(stored) => {
                text = model::rename_link(&text, &name, &stored);
                renamed.push(stored);
            }
            Err(reason) => {
                text = model::remove_link_lines(&text, &name);
                failed.push((name, reason));
            }
        }
    }
    // The task exists: an error here would have the human create it a second time. The pictures
    // whose link stays wrong are reported with the others.
    if text != written && client.set_task_description(&project, &task, &text).is_err() {
        let reason = "ui.description.error.upload";
        failed.extend(renamed.into_iter().map(|name| (name, reason)));
    }
    Ok(Outcome { task, failed })
}

pub(super) fn submit(
    shell: &mut Shell,
    launch: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.new_task;
    if st.busy {
        return;
    }
    let text = st.text.value(cx).trim().to_owned();
    let title = match st.name.read(cx).value().trim() {
        "" => title_of(&text),
        named => named.to_owned(),
    };
    if title.is_empty() {
        st.notice = Some(tr("ui.new.need_text"));
        cx.notify();
        return;
    }
    if place::blocked(shell) {
        return;
    }
    let st = &mut shell.new_task;
    let scope = st.links.scope(&st.side(&shell.store).tree);
    if launch && scope.is_empty() {
        st.notice = Some(tr("ui.new.need_project"));
        link_picker::open(shell, Place::NewTask, window, cx);
        return;
    }
    let side = st.side(&shell.store);
    let launcher = pickers::chosen(side, &scope, st.launcher.as_deref());
    let subject = options::subject(shell, &scope, launcher.as_deref());
    let start = launch_checks::may_start(shell, subject.as_ref());
    let repos = launch::repos_of(Place::NewTask.side(shell), &scope);
    let review = options::review_answer(shell, &scope);
    let st = &mut shell.new_task;
    let launch = match (launch, launcher) {
        (false, _) => None,
        (true, Some(orchestration)) => {
            // The line above the buttons says why.
            let Some(start) = start else {
                return;
            };
            let options = LaunchOptions {
                agent_review: review,
                ..st.options.of_launch(orchestration, &repos, &start, cx)
            };
            Some((options, start))
        }
        (true, None) => {
            st.notice = Some(tr("ui.new.need_agent"));
            cx.notify();
            return;
        }
    };
    st.busy = true;
    st.notice = None;
    shell.store.error = None;
    let project = scope.first().cloned();
    let files = st
        .pending
        .iter()
        .filter(|p| p.is_sent(&text))
        .map(|p| (p.name.clone(), p.file.clone()))
        .collect();
    let new = NewTask {
        title: title.clone(),
        description: text,
        links: st.links.clone(),
        ticket_url: st.ticket.url(),
    };
    let machine = st.machine.clone();
    description::spawn_on(
        Arc::clone(&shell.store.side(machine.as_ref()).client),
        window,
        cx,
        move |client| create(client, new, project, files),
        move |shell, result, window, cx| {
            // The dialog cannot change meanwhile.
            if let Ok(outcome) = &result {
                shell.store.settle(&outcome.task, machine.as_ref());
            }
            finish(shell, title, launch, result, window, cx)
        },
    );
    cx.notify();
}

/// The first task, written in the first-launch guide, which is over. The dialog opens only when
/// something is missing.
pub fn create_from_guide(
    shell: &mut Shell,
    links: Links,
    text: String,
    launch: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.new_task.link_to(links);
    shell.new_task.ticket.forget();
    shell.new_task.text.set_value(text, window, cx);
    shell.new_task.set_name(String::new(), window, cx);
    submit(shell, launch, window, cx);
    if !shell.new_task.busy {
        let notice = shell.new_task.notice.take();
        open(shell, window, cx);
        shell.new_task.notice = notice;
    }
}

/// The task exists, or not. `launch`: the one the human asked for, which leaves now.
fn finish(
    shell: &mut Shell,
    title: String,
    launch: Option<(LaunchOptions, Start)>,
    result: ClientResult<Outcome>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.new_task.busy = false;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            // Nothing exists: the form stays as it was, and says why. The red line of the
            // window, behind it, has the details.
            let machine = shell.new_task.machine.as_ref();
            let Some(problem) = shell.store.refusal(error, machine) else {
                return;
            };
            // Asked from the first-launch guide: the dialog was not there.
            open(shell, window, cx);
            shell.new_task.notice = Some(problem.text.clone().into());
            shell.store.error = Some(problem);
            cx.notify();
            return;
        }
    };
    let st = &mut shell.new_task;
    st.links_chosen = false;
    st.machine = None;
    let links = std::mem::take(&mut st.links);
    st.options.reset();
    st.ticket.forget();
    st.text.set_value("", window, cx);
    st.set_name(String::new(), window, cx);
    for pending in std::mem::take(&mut st.pending) {
        if let Some(image) = pending.preview {
            description::remember(shell, &outcome.task, &pending.name, image);
        }
    }
    for (file, reason) in &outcome.failed {
        description::fail(shell, &outcome.task, file, reason);
    }
    shell.store.refresh();
    // The human stays where they were, and is told what was done.
    close(shell);
    let files_missing = !outcome.failed.is_empty();
    let news = match launch {
        // A run copies the files when it starts. One is missing: the human decides.
        Some((options, start)) if !files_missing => {
            let task = NewLaunch {
                task: outcome.task,
                title,
                links,
            };
            launching::leave(shell, task, options, start, window, cx);
            return;
        }
        Some(_) => News::FilesNotLaunched,
        None if files_missing => News::Files,
        None => News::Created,
    };
    shell.checks.done();
    created::say(shell, outcome.task, title, news, window, cx);
}

#[cfg(test)]
mod tests {
    use super::{Incoming, NewTask, ProjectId, create, mock};
    use honeypot_client::ServiceClient;
    use honeypot_client::task_attachments::TaskAttachmentClient;

    #[test]
    fn a_task_is_created_then_gets_its_files() {
        let client = mock::MockClient::new();
        let new = |title: &str| NewTask {
            title: title.into(),
            description: title.into(),
            links: vec![ProjectId::from("inwink-front")].into(),
            ticket_url: None,
        };
        let main = || Some(ProjectId::from("inwink-front"));
        let png = Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        };
        let files = vec![("capture-1.png".to_owned(), png)];
        let done = create(&client, new("a"), main(), files).unwrap();
        assert!(done.failed.is_empty());
        let project = ProjectId::from("inwink-front");
        let stored = client.task_attachments(&project, &done.task).unwrap();
        assert_eq!(stored[0].file, "capture-1.png");

        // A file that cannot be read: the task is there all the same.
        let files = vec![("x.md".to_owned(), Incoming::File("no/such/x.md".into()))];
        let done = create(&client, new("b"), main(), files).unwrap();
        assert_eq!(done.failed.len(), 1);

        // A picture that cannot be read leaves no link behind.
        let link = honeypot_client::description::image_link("x.png");
        let task = NewTask {
            description: format!("avant\n{link}\naprès"),
            ..new("d")
        };
        let files = vec![("x.png".to_owned(), Incoming::File("no/such/x.png".into()))];
        let done = create(&client, task, main(), files).unwrap();
        let text = client.task_fields(&done.task).unwrap().description;
        assert_eq!(text, "avant\naprès");
    }
}
