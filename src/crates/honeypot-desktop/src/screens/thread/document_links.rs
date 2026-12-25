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
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{Target, target};
use honeypot_view::markdown_file::local_image;
use honeypot_view::tabs::Tab;

/// A file a link names, looked for in the folders of the task.
pub struct Opening {
    task: TaskId,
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
    let folders: Vec<String> = shell.thread.places.iter().map(|p| p.path.clone()).collect();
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
            let file = (folders.iter())
                .filter_map(|dir| local_image(dir, "", uri.as_ref()))
                .find(|file| file.is_file());
            match file {
                Some(file) => ImageSource::from(file),
                None => ImageSource::from(uri.clone()),
            }
        })
}

struct Hint(SharedString);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .text_color(c(theme::TEXT))
            .child(tooltip_body(std::slice::from_ref(&self.0)))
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
            look_for(shell, path, at, cx);
        }
        Target::Test { path, name } => look_for(shell, path, Spot::Words(name), cx),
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

/// Shows a picture of the folders of the task over the window.
fn enlarge(shell: &mut Shell, path: &str, cx: &mut Context<Shell>) {
    let files: Vec<_> = (shell.thread.places.iter())
        .filter_map(|place| local_image(&place.path, "", path))
        .collect();
    let read = cx.background_executor().spawn(async move {
        files.into_iter().find_map(|file| {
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

fn look_for(shell: &mut Shell, path: String, at: Spot, cx: &mut Context<Shell>) {
    if let Some(task) = shell.thread.task.clone() {
        shell.thread.opening = Some(Opening { task, path, at });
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
    for place in shell.thread.places.clone() {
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
