//! The pictures of a point on the phone: shown apart from the words, and written as the PC does
//! it, as `hp-point-…` files of the task linked from the text.

use axum::http::StatusCode;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::board::BoardTask;
use honeypot_client::description::{referenced_files, remove_link_lines};
use honeypot_core::{ProjectId, TaskId};
use honeypot_view::points::{self as model, PointDraft};

use crate::caller::Pc;
use crate::dto::{ImageBody, PictureWordsView, PointPictureView};
use crate::images::{self, MAX_IMAGES};
use crate::refusal::{Answer, Refusal};

/// The start of the name of a picture of a point: agents only get those a text they are given
/// links to.
const POINT_FILE: &str = honeypot_client::description::POINT_FILE;

/// The text without the lines that only show a picture of the task, and those pictures.
pub(super) fn split(task: &TaskId, text: &str) -> (String, Vec<PointPictureView>) {
    let mut words = text.to_owned();
    let mut pictures = Vec::new();
    for picture in model::pictures(text) {
        if !images::is_picture(&picture.file) {
            continue;
        }
        let without = remove_link_lines(&words, &picture.file);
        // A picture inside a sentence stays where it is.
        if without == words {
            continue;
        }
        words = without;
        pictures.push(PointPictureView {
            url: images::link("task", task.as_str(), &picture.file).url,
            file: picture.file,
            label: picture.label,
        });
    }
    words.truncate(words.trim_end().len());
    (words, pictures)
}

/// The words around the pictures of a form: the same as on the PC.
pub(super) fn words() -> PictureWordsView {
    let none = model::note_form(&PointDraft::default(), None).picture;
    let some = PointDraft::with_picture("a.png", model::For::Task);
    let some = model::note_form(&some, None).picture;
    PictureWordsView {
        photo: none.photo,
        other: some.photo,
        remove: none.remove,
    }
}

/// The files of `text` the human left on the form. `None`: all of them. A file the text does not
/// show is not found, whatever task has it.
pub(super) fn kept(task: &TaskId, text: &str, keep: Option<Vec<String>>) -> Answer<Vec<String>> {
    let shown: Vec<String> = (split(task, text).1.into_iter())
        .map(|picture| picture.file)
        .collect();
    let Some(keep) = keep else {
        return Ok(shown);
    };
    if keep.iter().any(|file| !shown.contains(file)) {
        return Err(Refusal::not_found());
    }
    Ok(shown.into_iter().filter(|f| keep.contains(f)).collect())
}

/// Writes the pictures a phone sent to the files of the task, and gives their names. All of them
/// or none. `already`: how many the text holds.
pub(super) fn store(
    pc: &Pc<'_>,
    task: &BoardTask,
    sent: Vec<ImageBody>,
    already: usize,
) -> Answer<Vec<String>> {
    if !sent.is_empty() && already + sent.len() > MAX_IMAGES {
        let refusal = Refusal::new(StatusCode::BAD_REQUEST, "too_many_images");
        return Err(refusal.with("max", MAX_IMAGES));
    }
    // Every one is checked before the first is written.
    let pictures = images::read(sent)?;
    let project = project_of(task);
    let now = jiff::Timestamp::now().as_nanosecond();
    let mut files = Vec::new();
    for (n, picture) in pictures.into_iter().enumerate() {
        let extension = match picture.media_type.as_str() {
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            _ => "png",
        };
        let name = format!("{POINT_FILE}{now}-{n}.{extension}");
        let upload = pc.upload_task_attachment(
            &project,
            &task.id,
            &name,
            &picture.media_type,
            picture.bytes,
        );
        match upload {
            Ok(stored) => files.push(stored.file),
            Err(error) => {
                discard(pc, task, &files);
                return Err(error.into());
            }
        }
    }
    Ok(files)
}

/// The words, then each picture on a line of its own.
pub(super) fn linked(words: &str, files: &[String]) -> String {
    let mut draft = PointDraft {
        text: words.trim().to_owned(),
        ..PointDraft::default()
    };
    for file in files {
        draft.add_picture(file);
    }
    draft.text.trim_end().to_owned()
}

/// Takes away what was written for something that did not happen. What a point already shows is
/// refused by the service and stays.
pub(super) fn discard(pc: &Pc<'_>, task: &BoardTask, files: &[String]) {
    let project = project_of(task);
    for file in files {
        let _ = pc.delete_task_attachment(&project, &task.id, file);
    }
}

/// Deletes the pictures a private point showed (`before`) that nothing shows any more: a photo of
/// a draft does not stay behind it.
pub(super) fn forget_private(pc: &Pc<'_>, task: &BoardTask, before: &str) {
    let Ok(private) = pc.private_points(&task.id) else {
        return;
    };
    let shared = task.points.iter().flat_map(|point| {
        let notes = point.rounds.iter().filter_map(|r| r.opinion.as_ref());
        let notes = notes.filter_map(|opinion| opinion.note.as_deref());
        std::iter::once(point.text.as_str()).chain(notes)
    });
    let texts = shared.chain(private.iter().map(|point| point.text.as_str()));
    let used: Vec<String> = texts.flat_map(referenced_files).collect();
    let gone: Vec<String> = (referenced_files(before).into_iter())
        .filter(|file| file.starts_with(POINT_FILE) && !used.contains(file))
        .collect();
    discard(pc, task, &gone);
}

fn project_of(task: &BoardTask) -> ProjectId {
    task.project().cloned().unwrap_or_else(|| NO_PROJECT.into())
}
