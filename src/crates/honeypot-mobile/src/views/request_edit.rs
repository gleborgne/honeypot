//! What was asked of a task, changed from the phone: its title, its words, its pictures, its
//! projects. The agents already at work do not read it again.

use axum::http::StatusCode;
use honeypot_client::Links;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::board::TaskChange;
use honeypot_client::description::{
    extension_for, image_link, next_capture_name, referenced_files, remove_link_lines,
};
use honeypot_core::TaskId;
use honeypot_view::project_picker::{Unfolded, lines, toggle};
use honeypot_view::project_tree::Node;
use sha2::{Digest, Sha256};

use super::logbook::or_nothing;
use crate::caller::{Pc, is_name};
use crate::dto::{ImageLink, LinkChoice, LinkKind, LinkRef, RequestEditBody, RequestEditView};
use crate::images;
use crate::refusal::{Answer, Refusal};

struct Asked {
    title: String,
    /// Without the links that end the description.
    text: String,
    /// The files these links show, in order.
    last: Vec<String>,
    /// Every file the description links to.
    files: Vec<String>,
    seen: String,
}

impl Asked {
    fn of(pc: &Pc<'_>, id: &TaskId) -> Answer<Self> {
        let fields = pc.task_fields(id)?;
        let files = referenced_files(&fields.description);
        let (text, last) = split(&fields.description, &files);
        let mut hash = Sha256::new();
        hash.update(fields.title.as_bytes());
        hash.update([0]);
        hash.update(fields.description.as_bytes());
        Ok(Self {
            title: fields.title,
            text,
            last,
            files,
            seen: format!("{:x}", hash.finalize()),
        })
    }
}

/// The words, and the pictures that follow them. A link among the words stays there.
fn split(description: &str, files: &[String]) -> (String, Vec<String>) {
    let mut text = description.trim_end();
    let mut last = Vec::new();
    while let Some(file) = (files.iter()).find(|file| text.ends_with(&image_link(file))) {
        let before = &text[..text.len() - image_link(file).len()];
        // At the end of a sentence, it is one of its words.
        if !before.is_empty() && !before.ends_with('\n') {
            break;
        }
        last.insert(0, file.clone());
        text = before.trim_end();
    }
    (text.to_owned(), last)
}

fn joined(text: &str, files: &[String]) -> String {
    let words = Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let links = files.iter().map(|file| image_link(file));
    words
        .into_iter()
        .chain(links)
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<RequestEditView> {
    let asked = Asked::of(pc, id)?;
    Ok(RequestEditView {
        files: (asked.files.iter())
            .filter(|file| is_name(file))
            .map(|file| file_link(id, file))
            .collect(),
        links: links(pc, id)?,
        title: asked.title,
        text: asked.text,
        seen: asked.seen,
    })
}

/// The linked ones first, in their order; then the others, as the menu of the PC lists them.
fn links(pc: &Pc<'_>, id: &TaskId) -> Answer<Vec<LinkChoice>> {
    let linked = pc.board_task(id)?.links();
    let tree = or_nothing(pc.project_tree())?;
    let known = lines(&tree, &pc.projects()?, &linked, "", Unfolded::All);
    let known = known.into_iter().filter_map(|line| {
        let (kind, id) = match line.node {
            Node::Project(id) => (LinkKind::Project, id.to_string()),
            Node::Group(id) => (LinkKind::Group, id.to_string()),
            Node::Loose => return None,
        };
        let name = line.name;
        Some(LinkChoice {
            kind,
            id,
            name,
            linked: false,
        })
    });
    let mut others: Vec<LinkChoice> = known.collect();
    let projects = linked.projects.iter();
    let groups = linked.groups.iter();
    let ids = (projects.map(|id| (LinkKind::Project, id.to_string())))
        .chain(groups.map(|id| (LinkKind::Group, id.to_string())));
    let mut all = Vec::new();
    for (kind, id) in ids {
        let at = others
            .iter()
            .position(|one| one.kind == kind && one.id == id);
        // A project that left the PC stays linked until somebody takes it out.
        let name = at.map_or_else(|| id.clone(), |at| others.remove(at).name);
        all.push(LinkChoice {
            kind,
            id,
            name,
            linked: true,
        });
    }
    all.extend(others);
    Ok(all)
}

/// Links the task to these and no other. A group takes the place of the projects it covers.
fn link(pc: &Pc<'_>, id: &TaskId, wanted: &[LinkRef]) -> Answer<()> {
    let offered = links(pc, id)?;
    let is_offered = |one: &LinkRef| (offered.iter()).any(|o| o.kind == one.kind && o.id == one.id);
    if !wanted.iter().all(is_offered) {
        return Err(Refusal::bad_request());
    }
    let tree = or_nothing(pc.project_tree())?;
    let mut chosen = Links::default();
    for kind in [LinkKind::Project, LinkKind::Group] {
        for one in wanted.iter().filter(|one| one.kind == kind) {
            let node = match kind {
                LinkKind::Project => Node::Project(one.id.as_str().into()),
                LinkKind::Group => Node::Group(one.id.as_str().into()),
            };
            chosen = toggle(&tree, &chosen, &node);
        }
    }
    if chosen != pc.board_task(id)?.links() {
        pc.link_task(id, chosen)?;
    }
    Ok(())
}

fn file_link(id: &TaskId, file: &str) -> ImageLink {
    images::link("task", id.as_str(), file)
}

pub(crate) fn save(pc: &Pc<'_>, id: &TaskId, body: RequestEditBody) -> Answer<()> {
    let title = body.title.trim();
    if title.is_empty() {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "words_needed"));
    }
    let pictures = images::read(body.images)?;
    let asked = Asked::of(pc, id)?;
    if asked.seen != body.seen {
        return Err(Refusal::conflict("request_changed"));
    }
    if !body.removed.iter().all(|file| asked.files.contains(file)) {
        return Err(Refusal::bad_request());
    }
    // First: the files below are kept under the main project, and a save tried again goes through.
    if let Some(wanted) = &body.links {
        link(pc, id, wanted)?;
    }
    let project = pc.board_task(id)?.project().cloned();
    let project = project.unwrap_or_else(|| NO_PROJECT.into());
    let mut files: Vec<String> = asked.last;
    files.retain(|file| !body.removed.contains(file));
    let mut taken = asked.files;
    taken.extend(
        pc.task_attachments(&project, id)?
            .into_iter()
            .map(|a| a.file),
    );
    for picture in pictures {
        let ext = extension_for(&picture.media_type).unwrap_or("png");
        let name = next_capture_name(taken.iter().map(String::as_str), ext);
        let stored =
            pc.upload_task_attachment(&project, id, &name, &picture.media_type, picture.bytes)?;
        taken.push(stored.file.clone());
        files.push(stored.file);
    }
    let kept = (body.removed.iter()).fold(body.text, |text, file| {
        let text = remove_link_lines(&text, file);
        text.replace(&image_link(file), "")
    });
    let change = TaskChange {
        title: Some(title.to_owned()),
        description: Some(joined(&kept, &files)),
        criteria: None,
    };
    pc.change_task(id, change)?;
    for file in &body.removed {
        // The request no longer shows it: a file that stays behind harms nobody.
        if let Err(error) = pc.delete_task_attachment(&project, id, file) {
            tracing::warn!(%error, "a picture taken out of a request stays on the disk");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_that_end_a_request_are_set_apart_from_its_words() {
        let text = "Do this ![capture 1](attachments/capture-1.png) first.\n\n\
                    ![capture 2](attachments/capture-2.png)\n\n\
                    ![capture 3](attachments/capture-3.png)\n";
        let (words, last) = split(text, &referenced_files(text));
        assert_eq!(
            words,
            "Do this ![capture 1](attachments/capture-1.png) first."
        );
        assert_eq!(last, ["capture-2.png", "capture-3.png"]);
        assert_eq!(joined(&words, &last), text.trim_end());

        let inline = "See ![capture 1](attachments/capture-1.png)";
        let (words, last) = split(inline, &referenced_files(inline));
        assert_eq!((words.as_str(), last.len()), (inline, 0));
        assert_eq!(joined("", &["capture-1.png".into()]), &inline[4..]);
    }
}
