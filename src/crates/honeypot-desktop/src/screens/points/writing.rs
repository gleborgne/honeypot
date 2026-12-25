//! Stage pasted images in memory. Persist the point only after its files have arrived.
use std::sync::Arc;

use super::*;
use honeypot_client::description as links;

pub(super) fn receive(
    shell: &mut Shell,
    files: Vec<Incoming>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.points;
    let Some(id) = st.target.as_ref().filter(|_| st.writing()) else {
        return;
    };
    let draft = st.drafts.entry(id.clone()).or_default();
    for file in files {
        let taken = links::referenced_files(&st.text.value(cx));
        let Some(name) = file.name(&taken).filter(|_| file.is_image()) else {
            st.error = Some(tr("ui.description.error.type"));
            continue;
        };
        let name = format!("hp-point-{}-{name}", jiff::Timestamp::now().as_nanosecond());
        st.text.insert_line(&links::image_link(&name), window, cx);
        draft.files.push((name, file));
    }
    cx.notify()
}

pub(crate) fn store(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.points;
    if !st.writing() {
        return;
    }
    let Some(t) = st.target.as_ref().and_then(|id| shell.store.board_task(id)) else {
        return;
    };
    let mut text = st.text.value(cx);
    if text.trim().is_empty() {
        return;
    }
    let project = project_of(t);
    let task = t.id.clone();
    let id = task.clone();
    let draft = &st.drafts[&task];
    let (review, replaces) = (draft.review, draft.replaces);
    let files: Vec<_> = draft
        .files
        .iter()
        .filter(|(name, _)| links::is_referenced(&text, name))
        .cloned()
        .collect();
    st.busy = true;
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            let mut uploaded = Vec::new();
            let result = (|| {
                for (name, file) in files {
                    let stored = description::upload(client, &project, &id, &name, file)?;
                    text = links::rename_link(&text, &name, &stored);
                    uploaded.push(stored);
                }
                client
                    .add_point(&id, &text, review, replaces)
                    .map_err(|_| "ui.points.failed")
            })();
            if result.is_err() {
                for name in uploaded {
                    let _ = client.delete_task_attachment(&project, &id, &name);
                }
            }
            result
        },
        move |this, result, w, cx| {
            let st = &mut this.points;
            st.busy = false;
            match result {
                Ok(()) => {
                    st.last = Some(task.clone());
                    st.drafts.insert(
                        task,
                        Draft {
                            review,
                            ..Default::default()
                        },
                    );
                    st.text.set_value("", w, cx);
                    if st.collect || replaces.is_some() {
                        st.text.focus(w, cx);
                    } else {
                        st.close();
                    }
                }
                Err(key) => st.error = Some(tr(key)),
            }
            cx.notify()
        },
    );
    cx.notify()
}
