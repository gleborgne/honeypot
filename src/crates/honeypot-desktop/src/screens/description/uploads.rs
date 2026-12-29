//! Adding files to a task: upload, paste, links in the text, failures.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use super::editing::{is_closed, spawn_on, start_writing};
use super::incoming::Incoming;
use super::{Mode, Upload};
use crate::app::Shell;
use crate::screens::prepare;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::i18n::{tr, trf};

/// The text where the picture of an added file shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkIn {
    /// Nowhere: the file goes with the task.
    Nothing,
    /// The description being written.
    Description,
    /// The page of a task never launched.
    Prepare,
}

/// Uploads one file under `name`, or the next free name when it is taken meanwhile.
/// The stored name, or the i18n key of the reason. Blocks: call it off the UI thread.
pub fn upload(
    client: &dyn ServiceClient,
    project: &ProjectId,
    task: &TaskId,
    name: &str,
    file: Incoming,
) -> Result<String, &'static str> {
    let ready = file.read()?;
    let wanted = name;
    let mut name = name.to_owned();
    let mut taken = Vec::new();
    for _ in 0..50 {
        match client.upload_task_attachment(
            project,
            task,
            &name,
            &ready.media_type,
            ready.bytes.clone(),
        ) {
            Ok(done) if !done.file.is_empty() => return Ok(done.file),
            Ok(_) => return Ok(name),
            Err(error) if model::is_name_taken(&error) => {
                taken.push(name);
                name = match (model::capture_number(wanted), wanted.rsplit_once('.')) {
                    (Some(_), Some((_, ext))) => {
                        model::next_capture_name(taken.iter().map(String::as_str), ext)
                    }
                    _ => model::free_name(wanted, &taken),
                };
            }
            Err(error) => return Err(model::upload_error_key(&error)),
        }
    }
    Err("ui.description.error.exists")
}

/// Files pasted or dropped on the description: the images get their link at the cursor, the
/// other files are attached to the task.
pub fn paste(
    shell: &mut Shell,
    files: Vec<Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.description.task.clone() else {
        return;
    };
    let (images, others): (Vec<_>, Vec<_>) = files.into_iter().partition(Incoming::is_image);
    if !images.is_empty() && !is_closed(shell, &task) {
        if !shell.description.editing || shell.description.mode != Mode::Write {
            start_writing(shell, &task, window, cx);
        }
        attach(shell, &task, images, LinkIn::Description, window, cx);
    }
    attach(shell, &task, others, LinkIn::Nothing, window, cx);
}

/// Adds files to a task and uploads them. `link`: the text that gets their link, at its cursor.
pub fn attach(
    shell: &mut Shell,
    task: &TaskId,
    files: Vec<Incoming>,
    link: LinkIn,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let task = task.clone();
    let Some(project) = shell
        .store
        .board_task(&task)
        .map(crate::screens::close_task::project_of)
    else {
        return;
    };
    if is_closed(shell, &task) {
        return;
    }
    let listed: Vec<String> = shell
        .store
        .at(&task)
        .client
        .task_attachments(&project, &task)
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.file)
        .collect();
    for image in files {
        let prepared = prepare::written(shell, &task);
        let st = &mut shell.description;
        let text = if let Some(text) = &prepared {
            text.value(cx)
        } else if st.editing && st.task.as_ref() == Some(&task) {
            st.editor.value(cx)
        } else {
            String::new()
        };
        let taken: Vec<String> = listed
            .iter()
            .cloned()
            .chain(model::referenced_files(&text))
            .chain(
                st.uploads
                    .iter()
                    .filter(|u| u.task == task)
                    .map(|u| u.file.clone()),
            )
            .chain(
                st.local
                    .keys()
                    .filter(|(t, _)| t == &task)
                    .map(|(_, f)| f.clone()),
            )
            .collect();
        let Some(name) = image.name(&taken) else {
            fail(shell, &task, "?", "ui.description.error.type");
            continue;
        };
        let shows = match link {
            LinkIn::Nothing => None,
            LinkIn::Description => Some(st.editor.clone()),
            LinkIn::Prepare => prepared,
        };
        if let Some(shows) = shows {
            shows.insert_line(&model::image_link(&name), window, cx);
        }
        if let Some(preview) = image.preview_image() {
            st.local.insert((task.clone(), name.clone()), preview);
        }
        st.uploads.push(Upload {
            task: task.clone(),
            file: name.clone(),
            link,
        });
        let (p, t, n) = (project.clone(), task.clone(), name.clone());
        let of = task.clone();
        let owner = project.clone();
        spawn_on(
            Arc::clone(&shell.store.at(&task).client),
            window,
            cx,
            move |client| upload(client, &p, &t, &n, image),
            move |shell, result, window, cx| {
                finish_upload(shell, &owner, &of, &name, result, window, cx)
            },
        );
    }
    cx.notify();
}

/// Keeps the reason a file did not reach the task, told next to its files.
pub fn fail(shell: &mut Shell, task: &TaskId, file: &str, reason: &str) {
    let text = trf(
        "ui.description.upload_failed",
        &[
            ("file", file.to_owned()),
            ("reason", tr(reason).to_string()),
        ],
    );
    shell
        .description
        .failures
        .push((task.clone(), text.to_string()));
}

/// An upload ended: the link follows a renamed file, or goes away with a failed one.
fn finish_upload(
    shell: &mut Shell,
    owner: &ProjectId,
    of: &TaskId,
    name: &str,
    result: Result<String, &'static str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let prepared = prepare::written(shell, of);
    let st = &mut shell.description;
    let Some(ix) = st
        .uploads
        .iter()
        .position(|u| u.file == name && &u.task == of)
    else {
        return;
    };
    let upload = st.uploads.remove(ix);
    let task = upload.task;
    let mut edit = |change: &dyn Fn(&str) -> String| {
        if upload.link == LinkIn::Prepare {
            if let Some(text) = &prepared {
                text.rewrite(change, window, cx);
            }
        } else if st.task.as_ref() == Some(&task) && st.editing {
            st.editor.rewrite(change, window, cx);
        } else if let Some(draft) = st.drafts.get_mut(&task) {
            draft.text = change(&draft.text);
        }
    };
    match result {
        Ok(stored) => {
            if stored != name {
                edit(&|text| model::rename_link(text, name, &stored));
            }
            if let Some(image) = st.local.remove(&(task.clone(), name.to_owned())) {
                shell.store.at(&task).thumbs.remember(
                    AttachmentSource::Task(owner.clone(), task.clone()),
                    stored,
                    image,
                );
            }
        }
        Err(key) => {
            edit(&|text| model::remove_link_lines(text, name));
            st.local.remove(&(task.clone(), name.to_owned()));
            if key == "ui.description.error.closed" {
                st.closed.insert(task.clone());
            }
            fail(shell, &task, name, key);
        }
    }
    cx.notify();
}
