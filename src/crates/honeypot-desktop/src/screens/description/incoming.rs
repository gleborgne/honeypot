//! Files pasted, dropped or picked, before they are read and checked.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::*;

use crate::app::Shell;
use crate::dictation;
use crate::screens::add_folder;
use honeypot_client::description as model;
use honeypot_ui::components::{AppIcon, IconBtnKind, icon_button};
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown_box::{MarkdownBox, OnPaste};
use honeypot_view::viewmodel;

/// A file pasted, dropped or picked, before it is read and checked.
#[derive(Debug, Clone)]
pub enum Incoming {
    /// The bytes of a copied image and their media type (a Windows screenshot is `image/bmp`).
    Bytes { media_type: String, bytes: Vec<u8> },
    /// A file of the disk, of any type, read off the UI thread.
    File(PathBuf),
}

/// What receives files: the form of a new task, a task being prepared.
pub type Receive = fn(&mut Shell, Vec<Incoming>, &mut Window, &mut Context<Shell>);

impl Incoming {
    /// The name to store it under, free among `taken`: `capture-<n>` for a copied image (a BMP
    /// is stored as PNG), else the name of the file. `None` for an image format the service
    /// would refuse.
    pub fn name(&self, taken: &[String]) -> Option<String> {
        match self {
            Self::Bytes { media_type, .. } => {
                let ext = model::extension_for(media_type).or(match media_type.as_str() {
                    "image/bmp" | "image/x-bmp" => Some("png"),
                    _ => None,
                })?;
                Some(model::next_capture_name(
                    taken.iter().map(String::as_str),
                    ext,
                ))
            }
            Self::File(path) => {
                let name = path.file_name()?.to_string_lossy();
                Some(model::free_name(&model::stored_name(&name), taken))
            }
        }
    }

    pub fn is_image(&self) -> bool {
        match self {
            Self::Bytes { .. } => true,
            Self::File(path) => viewmodel::image_media_type(&path.to_string_lossy()).is_some(),
        }
    }

    /// The image drawn at once, before the service has it (clipboard bytes only).
    pub fn preview_image(&self) -> Option<Arc<Image>> {
        match self {
            Self::Bytes { media_type, bytes } => Some(Arc::new(Image::from_bytes(
                ImageFormat::from_mime_type(media_type).unwrap_or(ImageFormat::Png),
                bytes.clone(),
            ))),
            Self::File(_) => None,
        }
    }

    /// Reads and checks the file, converts an image. Blocks: call it off the UI thread.
    pub fn read(self) -> Result<model::ReadyFile, &'static str> {
        let (media_type, bytes) = match self {
            Self::Bytes { media_type, bytes } => (media_type, bytes),
            Self::File(path) => {
                let image = viewmodel::image_media_type(&path.to_string_lossy());
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                if size > model::MAX_ATTACHMENT_BYTES as u64 {
                    return Err("ui.description.error.too_large");
                }
                let bytes = std::fs::read(&path).map_err(|_| "ui.description.error.unreadable")?;
                let Some(media_type) = image else {
                    return Ok(model::ReadyFile {
                        media_type: "application/octet-stream".into(),
                        bytes,
                    });
                };
                (media_type.to_owned(), bytes)
            }
        };
        model::prepare_image(&media_type, bytes)
    }
}

/// The files of a clipboard item: copied images, then copied files. Text gives none (the paste
/// stays a text paste).
pub fn incoming(item: &ClipboardItem) -> Vec<Incoming> {
    let mut out = Vec::new();
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => out.push(Incoming::Bytes {
                media_type: image.format.mime_type().to_owned(),
                bytes: image.bytes.clone(),
            }),
            ClipboardEntry::ExternalPaths(paths) => out.extend(dropped(paths)),
            ClipboardEntry::String(_) => {}
        }
    }
    out
}

/// The files among dropped or copied paths; folders are left out.
fn dropped(paths: &ExternalPaths) -> Vec<Incoming> {
    paths
        .paths()
        .iter()
        .filter(|p| !p.is_dir())
        .map(|p| Incoming::File(p.clone()))
        .collect()
}

/// Files dropped on a screen that takes them. Folders alone are for the window: it asks to add
/// them as projects.
pub fn take_drop(
    shell: &mut Shell,
    paths: &ExternalPaths,
    receive: Receive,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let files = dropped(paths);
    if files.is_empty() {
        add_folder::propose(shell, paths, None, window, cx);
    } else {
        receive(shell, files, window, cx);
    }
}

/// The paste of an editor: files go to `receive`, text stays a text paste.
pub fn on_paste(receive: Receive, cx: &Context<Shell>) -> OnPaste {
    let weak = cx.weak_entity();
    Rc::new(move |item, window, app| {
        let files = incoming(item);
        if files.is_empty() {
            return false;
        }
        // After the paste action: the editor is still busy with it.
        let weak = weak.clone();
        window.defer(app, move |window, app| {
            let _ = weak.update(app, |shell, cx| receive(shell, files, window, cx));
        });
        true
    })
}

/// The buttons of an editor after the formatting ones: "add a file", and the microphone.
pub fn tools(
    id: &'static str,
    text: &MarkdownBox,
    receive: Receive,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let attach = icon_button(id, AppIcon::Attach, tr("ui.files.add"), IconBtnKind::Ghost)
        .on_click(cx.listener(move |_, _, window, cx| pick_files(receive, window, cx)));
    let id = SharedString::from(format!("{id}-dictate"));
    let microphone = dictation::button(id, text.editor().clone(), cx);
    vec![attach.into_any_element(), microphone.into_any_element()]
}

/// Opens the system file picker and hands over the chosen files.
pub fn pick_files(receive: Receive, window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: true,
        prompt: Some(tr("ui.files.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let files = paths.into_iter().map(Incoming::File).collect();
        let _ = this.update_in(cx, |shell, window, cx| receive(shell, files, window, cx));
    })
    .detach();
}
