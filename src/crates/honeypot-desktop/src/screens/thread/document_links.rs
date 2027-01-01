//! The links of a document: a file at its line, a test, a point, another document, a picture, a
//! page of the web. And how its text looks.

use std::sync::Arc;

use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::{file_page, open_tab};
use crate::app::Shell;
use honeypot_client::{ClientError, FileContent};
use honeypot_ui::components::tooltip_body;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown_pictures::DocumentPictures;
use honeypot_ui::motion;
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{Target, target};
use honeypot_view::markdown_file::image_here;
use honeypot_view::points::folders_of;
use honeypot_view::tabs::Tab;

/// A file a link names, looked for in the folders of the task.
pub struct Opening {
    task: TaskId,
    /// The repository it is in, when who asked knows.
    repo: Option<String>,
    path: String,
    at: Spot,
}

enum Spot {
    Start,
    Line(u32),
    /// The line that has these words: the name of a test.
    Words(String),
}

/// The text of a document, with its links.
pub(super) fn dressed(view: TextView, shell: &Shell, cx: &mut Context<Shell>) -> TextView {
    let names = document_names(shell);
    let (kept, said) = (Arc::clone(&names), Arc::clone(&names));
    let weak = cx.entity().downgrade();
    let folders = folders(shell);
    let pictures = pictures(shell);
    let view = match &pictures {
        Some(pictures) => pictures.dress(view),
        None => view,
    };
    let style = TextViewStyle::default()
        .paragraph_gap(rems(0.6))
        .heading_font_size(|level, _| match level {
            1 | 2 => theme::text_heading(),
            _ => theme::text_lead(),
        });
    view.selectable(true)
        .style(style)
        .text_size(theme::text_lead())
        .line_height(relative(1.6))
        // What a click could not open reads as plain words.
        .link(move |link, _| known(&link.url, &kept).map(|_| link.clone()))
        .link_tooltip(move |url, _, cx| {
            let hint = known(url, &said).map(|target| target.hint());
            let hint: SharedString = hint.unwrap_or_default().into();
            cx.new(|_| Hint(hint)).into()
        })
        .on_link_click(move |url, _, window, cx| {
            let Some(target) = known(url, &names) else {
                return;
            };
            let weak = weak.clone();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |shell, cx| open(shell, target, window, cx));
            });
        })
        .image_source(move |uri: &SharedUri| {
            let kept = pictures.as_ref().and_then(|p| p.image_source(uri));
            if let Some(kept) = kept {
                return kept;
            }
            let mut files = folders.iter();
            match files.find_map(|dir| image_here(dir, "", uri.as_ref())) {
                Some(file) => ImageSource::from(file),
                None => ImageSource::from(uri.clone()),
            }
        })
}

/// The pictures kept with the documents of the task, on its machine.
fn pictures(shell: &Shell) -> Option<DocumentPictures> {
    let task = shell.thread.task.as_ref()?;
    Some(DocumentPictures::new(&shell.store.at(task).thumbs, task))
}

/// The folders of the task on this computer. None for a task of another machine: the same path here
/// is another copy, or another project.
fn folders(shell: &Shell) -> Vec<String> {
    if shell.open_machine().is_some() {
        return Vec::new();
    }
    shell.thread.places.iter().map(|p| p.path.clone()).collect()
}

struct Hint(SharedString);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hint = div().text_color(c(theme::TEXT));
        motion::tip(hint.child(tooltip_body(std::slice::from_ref(&self.0))))
    }
}

fn document_names(shell: &Shell) -> Arc<Vec<String>> {
    let documents = shell.thread.documents.iter();
    Arc::new(documents.map(|d| d.name.clone()).collect())
}

fn known(url: &str, names: &[String]) -> Option<Target> {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    target(url, &names)
}

pub(super) fn open(
    shell: &mut Shell,
    target: Target,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    match target {
        Target::File { path, line } => {
            let at = line.map_or(Spot::Start, Spot::Line);
            look_for(shell, None, path, at, cx);
        }
        Target::Test { path, name } => look_for(shell, None, path, Spot::Words(name), cx),
        Target::Item { document, id } => {
            let tab = Tab::Document(document);
            open_tab(shell, tab.clone(), cx);
            super::document_items::show(shell, &tab, &id, window, cx);
        }
        Target::Document(name) => open_tab(shell, Tab::Document(name), cx),
        Target::Image(path) => enlarge(shell, &path, cx),
        Target::Web(url) => {
            if let Err(why) = crate::opener::open_url(&url) {
                shell.store.error = Some(why.into());
                cx.notify();
            }
        }
    }
}

/// Shows a picture of the documents or of the folders of the task over the window.
fn enlarge(shell: &mut Shell, path: &str, cx: &mut Context<Shell>) {
    if let Some(image) = pictures(shell).and_then(|p| p.image(path)) {
        if image.is_some() {
            shell.lightbox = image;
            cx.notify();
        }
        return;
    }
    if shell.open_machine().is_some() {
        shell.store.error = Some(tr("ui.document.image_away").to_string().into());
        cx.notify();
        return;
    }
    let (folders, path) = (folders(shell), path.to_owned());
    let read = cx.background_executor().spawn(async move {
        folders.iter().find_map(|dir| {
            let file = image_here(dir, "", &path)?;
            let ending = file.extension()?.to_str()?.to_lowercase();
            let format = match ending.as_str() {
                "png" => ImageFormat::Png,
                "jpg" | "jpeg" => ImageFormat::Jpeg,
                "webp" => ImageFormat::Webp,
                "gif" => ImageFormat::Gif,
                "svg" => ImageFormat::Svg,
                _ => return None,
            };
            Some(Image::from_bytes(format, std::fs::read(file).ok()?))
        })
    });
    cx.spawn(async move |this, cx| {
        let image = read.await;
        let _ = this.update(cx, |shell, cx| {
            match image {
                Some(image) => shell.lightbox = Some(Arc::new(image)),
                None => shell.store.error = Some(tr("ui.document.no_place").to_string().into()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// Opens a file of this repository at its line.
pub(super) fn open_in(
    shell: &mut Shell,
    repo: Option<String>,
    path: String,
    line: Option<u32>,
    cx: &mut Context<Shell>,
) {
    let at = line.map_or(Spot::Start, Spot::Line);
    look_for(shell, repo, path, at, cx);
}

fn look_for(
    shell: &mut Shell,
    repo: Option<String>,
    path: String,
    at: Spot,
    cx: &mut Context<Shell>,
) {
    if let Some(task) = shell.thread.task.clone() {
        shell.thread.opening = Some(Opening {
            task,
            repo,
            path,
            at,
        });
        resume(shell);
    }
    cx.notify();
}

/// Opens the file once the service said which folder has it. Called again each time something
/// arrives.
pub(super) fn resume(shell: &mut Shell) {
    let Some(opening) = shell.thread.opening.take() else {
        return;
    };
    if shell.thread.task.as_ref() != Some(&opening.task) {
        return;
    }
    let client = Arc::clone(&shell.store.at(&opening.task).client);
    let mut waiting = !shell.thread.places_read;
    let places = shell.thread.places.clone();
    for place in folders_of(&places, opening.repo.as_deref()) {
        match client.file(&opening.task, &place.id, &opening.path) {
            Ok(FileContent::Missing) => {}
            Ok(content) => {
                let line = match (&opening.at, &content) {
                    (Spot::Line(line), _) => Some(*line),
                    (Spot::Words(words), FileContent::Text { text }) => {
                        let found = text.lines().position(|line| line.contains(words.as_str()));
                        found.and_then(|ix| u32::try_from(ix + 1).ok())
                    }
                    _ => None,
                };
                let tab = Tab::File {
                    place: place.id.clone(),
                    path: opening.path.clone(),
                };
                shell.thread.change_tabs(|tabs| tabs.show(tab.clone()));
                file_page::read(shell, &opening.task, &tab, &place.id, &opening.path);
                if let Some(line) = line {
                    shell.thread.page_mut(&tab).source.show_line(line);
                }
                return;
            }
            Err(ClientError::Loading) => waiting = true,
            Err(_) => {}
        }
    }
    if waiting {
        shell.thread.opening = Some(opening);
    } else {
        shell.store.error = Some(tr("ui.document.no_place").to_string().into());
    }
}
