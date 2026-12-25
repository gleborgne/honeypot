//! From what was written to a task: its name, its files, then its run when it is asked for.

use super::*;
use crate::screens::launch::LaunchDialog;
use honeypot_client::board::NewTask;

/// Longest name taken from the text, in characters.
const TITLE_CHARS: usize = 80;

/// The name of a task from what the human wrote: its first line with words, without its
/// Markdown marks, cut at a word.
fn title_of(text: &str) -> String {
    let text = model::without_images(text).replace("**", "");
    let line = text
        .lines()
        .map(|l| {
            let l = l.trim().trim_start_matches(['#', '-', '*', '>', ' ']);
            l.strip_prefix("[ ] ").unwrap_or(l).trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE_CHARS).collect();
    let cut = match cut.rsplit_once(' ') {
        Some((words, _)) if words.chars().count() > TITLE_CHARS / 2 => words.to_owned(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ', '.']))
}

/// What the creation did. The task exists whatever happens next.
struct Outcome {
    task: TaskId,
    /// `(file, reason key)` of those that did not go through.
    failed: Vec<(String, &'static str)>,
    /// `None`: no launch asked.
    launched: Option<ClientResult<()>>,
}

/// `project`: the main one, whose folder keeps the files.
fn create(
    client: &dyn ServiceClient,
    new: NewTask,
    project: Option<ProjectId>,
    files: Vec<(String, Incoming)>,
    launch: Option<LaunchOptions>,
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
    // A run copies the files when it starts: they go first. One is missing: the human decides.
    let launched = launch
        .filter(|_| failed.is_empty())
        .map(|options| client.start_execution(&task, options).map(|_| ()));
    Ok(Outcome {
        task,
        failed,
        launched,
    })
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
    let title = title_of(&text);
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
    let st = &mut shell.new_task;
    let launch = match (launch, launcher) {
        (false, _) => None,
        (true, Some(orchestration)) => {
            // The line above the buttons says why.
            let Some(start) = start else {
                return;
            };
            let options = st.options.of_launch(orchestration, &repos, &start, cx);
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
    };
    let wanted = launch.as_ref().map(|(options, _)| options.clone());
    let machine = st.machine.clone();
    description::spawn_on(
        Arc::clone(&shell.store.side(machine.as_ref()).client),
        window,
        cx,
        move |client| match launch {
            Some((options, start)) => start.leave(client, || {
                create(client, new, project, files, Some(options))
            }),
            None => create(client, new, project, files, None),
        },
        move |shell, result, window, cx| {
            // The dialog cannot change meanwhile.
            if let Ok(outcome) = &result {
                shell.store.settle(&outcome.task, machine.as_ref());
            }
            finish(shell, title, wanted, result, window, cx)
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
    shell.new_task.text.set_value(text, window, cx);
    submit(shell, launch, window, cx);
    if !shell.new_task.busy {
        let notice = shell.new_task.notice.take();
        open(shell, window, cx);
        shell.new_task.notice = notice;
    }
}

/// `wanted`: the launch the human asked for.
fn finish(
    shell: &mut Shell,
    title: String,
    wanted: Option<LaunchOptions>,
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
    st.text.set_value("", window, cx);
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
    let asked = wanted.is_some();
    // The task exists: the next try starts that one, with the same choices.
    if let (Some(options), Some(Err(error))) = (wanted, &outcome.launched) {
        let recipe = Some(options.orchestration.clone());
        let task = outcome.task.clone();
        let dialog = LaunchDialog::new(task, title.clone(), links, recipe, &shell.store);
        shell.launch = Some(dialog.refused(options, error));
        shell.checks.retry(&outcome.task);
    } else {
        shell.checks.done();
    }
    let done = created::Done {
        files_missing: !outcome.failed.is_empty(),
        wanted: asked,
        launched: matches!(outcome.launched, Some(Ok(()))),
    };
    created::say(shell, outcome.task, title, done, window, cx);
}

#[cfg(test)]
mod tests {
    use super::{Incoming, LaunchOptions, NewTask, ProjectId, TITLE_CHARS, create, mock, title_of};
    use honeypot_client::ServiceClient;
    use honeypot_client::task_attachments::TaskAttachmentClient;

    #[test]
    fn the_first_line_names_the_task() {
        assert_eq!(
            title_of("\n  # Trier les sessions\nsuite"),
            "Trier les sessions"
        );
        assert_eq!(title_of("- une puce"), "une puce");
        assert_eq!(title_of("- [ ] **trier** les dates"), "trier les dates");
        assert_eq!(
            title_of("![capture 1](attachments/capture-1.png)\nTrier"),
            "Trier"
        );
        assert_eq!(title_of("   \n"), "");
        let long = "Dans le programme, les sessions ne sont pas triées par heure de début quand \
                    on change de jour";
        assert_eq!(
            title_of(long),
            "Dans le programme, les sessions ne sont pas triées par heure de début quand on…"
        );
        assert!(title_of(&"é".repeat(200)).chars().count() <= TITLE_CHARS + 1);
    }

    #[test]
    fn a_task_is_created_then_gets_its_files_then_starts() {
        let client = mock::MockClient::new();
        let new = |title: &str| NewTask {
            title: title.into(),
            description: title.into(),
            links: vec![ProjectId::from("inwink-front")].into(),
        };
        let main = || Some(ProjectId::from("inwink-front"));
        let png = Incoming::Bytes {
            media_type: "image/png".into(),
            bytes: vec![1, 2, 3],
        };
        let launch = || {
            Some(LaunchOptions {
                orchestration: "feature-standard".into(),
                ..Default::default()
            })
        };
        let files = vec![("capture-1.png".to_owned(), png)];
        let done = create(&client, new("a"), main(), files, launch()).unwrap();
        assert!(done.failed.is_empty());
        assert!(matches!(done.launched, Some(Ok(()))));
        let project = ProjectId::from("inwink-front");
        let stored = client.task_attachments(&project, &done.task).unwrap();
        assert_eq!(stored[0].file, "capture-1.png");

        // A file that cannot be read: the task is there, not started.
        let files = vec![("x.md".to_owned(), Incoming::File("no/such/x.md".into()))];
        let done = create(&client, new("b"), main(), files, launch()).unwrap();
        assert_eq!(done.failed.len(), 1);
        assert!(done.launched.is_none());

        // A picture that cannot be read leaves no link behind.
        let link = honeypot_client::description::image_link("x.png");
        let task = NewTask {
            description: format!("avant\n{link}\naprès"),
            ..new("d")
        };
        let files = vec![("x.png".to_owned(), Incoming::File("no/such/x.png".into()))];
        let done = create(&client, task, main(), files, None).unwrap();
        let text = client.task_fields(&done.task).unwrap().description;
        assert_eq!(text, "avant\naprès");

        let done = create(&client, new("c"), main(), vec![], None).unwrap();
        assert!(done.launched.is_none());
    }
}
