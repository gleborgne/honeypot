//! The rich description of a task: Markdown text with screenshots stored next to the task
//! (`attachments/<file>`). Pure logic only (names, links, references, upload errors); the
//! screen lives in `screens/description.rs`.
//!
//! Pasted images are named on this side, `capture-<n>.<ext>`, with the first number after the
//! highest one already used, so the Markdown link is known before the upload ends.

use crate::ClientError;

/// Bytes per image the service accepts (`413` above).
pub const MAX_ATTACHMENT_BYTES: usize = 20 * 1024 * 1024;

/// Folder of the task's images, as the Markdown links name it.
pub const ATTACHMENTS_DIR: &str = "attachments/";

/// The file extension of a media type the service accepts; `None` for any other type.
pub fn extension_for(media_type: &str) -> Option<&'static str> {
    match media_type {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// The number of a `capture-<n>.<ext>` file; `None` for any other name.
pub fn capture_number(file: &str) -> Option<u32> {
    let rest = file.strip_prefix("capture-")?;
    let (number, ext) = rest.split_once('.')?;
    if ext.is_empty() || number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

/// The name of the next pasted image: one more than the highest `capture-<n>` in `taken`
/// (the task's images, the files the text links to, the uploads in progress).
pub fn next_capture_name<'a>(taken: impl IntoIterator<Item = &'a str>, ext: &str) -> String {
    let highest = taken
        .into_iter()
        .filter_map(capture_number)
        .max()
        .unwrap_or(0);
    format!("capture-{}.{ext}", highest + 1)
}

/// The name of a file given to the task, as the service stores it: its base name with anything
/// outside `[A-Za-z0-9._-]` turned into `-`.
pub fn stored_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let mut name = name.trim_matches('.').to_owned();
    while name.contains("..") {
        name = name.replace("..", ".");
    }
    if name.is_empty() { "file".into() } else { name }
}

/// `wanted`, or `<stem>-<n>.<ext>` with the first free number when `taken` holds it.
pub fn free_name(wanted: &str, taken: &[String]) -> String {
    let used = |name: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(name));
    if !used(wanted) {
        return wanted.to_owned();
    }
    let (stem, ext) = match wanted.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (wanted, String::new()),
    };
    (2..)
        .map(|n| format!("{stem}-{n}{ext}"))
        .find(|name| !used(name))
        .unwrap_or_default()
}

/// The Markdown of an image of the task: `![capture 3](attachments/capture-3.png)`.
pub fn image_link(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!(
        "![{}]({ATTACHMENTS_DIR}{file})",
        stem.replace(['-', '_'], " ")
    )
}

/// The text to insert at byte `cursor` of `text` so that `line` stands on its own line:
/// a line break before it unless the cursor starts a line, one after it unless a line break
/// already follows.
pub fn line_insertion(text: &str, cursor: usize, line: &str) -> String {
    let cursor = floor_char_boundary(text, cursor);
    let before = &text[..cursor];
    let after = &text[cursor..];
    let mut out = String::new();
    if !before.is_empty() && !before.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(line);
    if !after.starts_with('\n') {
        out.push('\n');
    }
    out
}

fn floor_char_boundary(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// The files of `attachments/` the text links to (images or plain links), in order, once each.
pub fn referenced_files(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let needle = format!("]({ATTACHMENTS_DIR}");
    let needle_dot = format!("](./{ATTACHMENTS_DIR}");
    for pattern in [needle.as_str(), needle_dot.as_str()] {
        let mut rest = text;
        while let Some(at) = rest.find(pattern) {
            rest = &rest[at + pattern.len()..];
            let end = rest
                .find(|ch: char| ch == ')' || ch.is_whitespace())
                .unwrap_or(rest.len());
            let file = &rest[..end];
            if !file.is_empty() && !out.iter().any(|f| f == file) {
                out.push(file.to_owned());
            }
        }
    }
    out
}

/// The text links to `attachments/<file>`.
pub fn is_referenced(text: &str, file: &str) -> bool {
    referenced_files(text).iter().any(|f| f == file)
}

/// The text without the lines that only hold the link of `file` (a failed upload).
pub fn remove_link_lines(text: &str, file: &str) -> String {
    let link = image_link(file);
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.trim() != link {
            out.push_str(line);
        }
    }
    out
}

/// The text read as plain text (a short summary beside the task): the lines that only show
/// an image are left out, and so are the blank lines they leave twice.
pub fn without_images(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let image_only = t.starts_with("![") && t.ends_with(')') && t.contains("](");
        if image_only || (t.is_empty() && out.last().is_none_or(|l| l.trim().is_empty())) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out.join("\n")
}

/// A piece of a text, as it is drawn to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// Files of the task shown one after the other, with nothing between them.
    Pictures(Vec<String>),
}

/// The file of a line that only shows a picture of the task.
fn picture_line(line: &str) -> Option<&str> {
    let (_, rest) = line.trim().strip_prefix("![")?.split_once("](")?;
    let rest = rest.strip_prefix("./").unwrap_or(rest);
    let file = rest.strip_prefix(ATTACHMENTS_DIR)?.strip_suffix(')')?;
    (!file.is_empty() && !file.contains([')', ' '])).then_some(file)
}

/// The text cut where it shows pictures of the task on lines of their own. A picture inside a
/// sentence or a block of code stays in the text.
pub fn parts(text: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut words = String::new();
    let mut in_code = false;
    for line in text.lines() {
        let fence = line.trim_start();
        if fence.starts_with("```") || fence.starts_with("~~~") {
            in_code = !in_code;
        }
        let Some(file) = picture_line(line).filter(|_| !in_code) else {
            words.push_str(line);
            words.push('\n');
            continue;
        };
        if !words.trim().is_empty() {
            parts.push(Part::Text(std::mem::take(&mut words)));
        }
        words.clear();
        if let Some(Part::Pictures(files)) = parts.last_mut() {
            files.push(file.to_owned());
        } else {
            parts.push(Part::Pictures(vec![file.to_owned()]));
        }
    }
    if !words.trim().is_empty() {
        parts.push(Part::Text(words));
    }
    parts
}

/// Start of the name of a picture that belongs to a point of the task (`screens/points`).
pub const POINT_FILE: &str = "hp-point-";

/// The text with every link to `old` pointing to `new` instead (a name already taken).
pub fn rename_link(text: &str, old: &str, new: &str) -> String {
    text.replace(&image_link(old), &image_link(new)).replace(
        &format!("({ATTACHMENTS_DIR}{old})"),
        &format!("({ATTACHMENTS_DIR}{new})"),
    )
}

/// The draft differs from the saved text. Line endings do not count (`\r\n` from a Windows
/// paste), nor trailing blank space at the end.
pub fn is_dirty(saved: &str, draft: &str) -> bool {
    let (saved, draft) = (saved.trim_end(), draft.trim_end());
    saved != draft && saved.lines().ne(draft.lines())
}

/// Why an upload failed, as the i18n key shown next to the image.
pub fn upload_error_key(error: &ClientError) -> &'static str {
    match error {
        ClientError::Api { code, .. } => match code.as_str() {
            "attachment_too_large" | "payload_too_large" | "too_large" => {
                "ui.description.error.too_large"
            }
            "task_closed" => "ui.description.error.closed",
            "attachment_exists" => "ui.description.error.exists",
            _ => "ui.description.error.upload",
        },
        ClientError::Unavailable(_) => "ui.description.error.unavailable",
        _ => "ui.description.error.upload",
    }
}

/// The name is already taken on the service: try the next number.
pub fn is_name_taken(error: &ClientError) -> bool {
    matches!(error, ClientError::Api { code, .. } if code == "attachment_exists")
}

/// A file ready to upload: its media type and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyFile {
    pub media_type: String,
    pub bytes: Vec<u8>,
}

/// Turns clipboard image bytes into an image the service accepts. PNG, JPEG, GIF and WebP pass
/// as they are; a raster in another format (a Windows screenshot arrives as BMP) is converted
/// to PNG. SVG and unreadable bytes are refused. On refusal, the i18n key of the reason.
///
/// Converting may take a moment on a large screenshot: call it off the UI thread.
pub fn prepare_image(media_type: &str, bytes: Vec<u8>) -> Result<ReadyFile, &'static str> {
    let ready = if extension_for(media_type).is_some() {
        ReadyFile {
            media_type: media_type.to_owned(),
            bytes,
        }
    } else {
        let format = match media_type {
            "image/bmp" | "image/x-bmp" => image::ImageFormat::Bmp,
            _ => return Err("ui.description.error.type"),
        };
        let decoded = image::load_from_memory_with_format(&bytes, format)
            .map_err(|_| "ui.description.error.unreadable")?;
        let mut png = Vec::new();
        decoded
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .map_err(|_| "ui.description.error.unreadable")?;
        ReadyFile {
            media_type: "image/png".into(),
            bytes: png,
        }
    };
    if ready.bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err("ui.description.error.too_large");
    }
    Ok(ready)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_on_their_own_lines_are_set_apart() {
        let text = "Avant\n\n![a](attachments/a.png)\n\n![b](./attachments/b.png)\nAprès \
                    ![c](attachments/c.png)\n```\n![d](attachments/d.png)\n```";
        assert_eq!(
            parts(text),
            vec![
                Part::Text("Avant\n\n".into()),
                Part::Pictures(vec!["a.png".into(), "b.png".into()]),
                Part::Text(
                    "Après ![c](attachments/c.png)\n```\n![d](attachments/d.png)\n```\n".into()
                ),
            ]
        );
        assert!(parts(" \n").is_empty());
        let web = "![x](https://example.com/x.png)";
        assert_eq!(parts(web), vec![Part::Text(format!("{web}\n"))]);
    }

    #[test]
    fn a_summary_leaves_the_image_lines_out() {
        let text = "Intro :\n\n![capture 1](attachments/capture-1.png)\n\nFin.\n\n![x](./attachments/a.png)\n";
        assert_eq!(without_images(text), "Intro :\n\nFin.");
        assert_eq!(without_images("a ![x](y) b"), "a ![x](y) b");
    }

    #[test]
    fn media_types_give_their_extension() {
        assert_eq!(extension_for("image/png"), Some("png"));
        assert_eq!(extension_for("image/jpeg"), Some("jpg"));
        assert_eq!(extension_for("image/gif"), Some("gif"));
        assert_eq!(extension_for("image/webp"), Some("webp"));
        assert_eq!(extension_for("image/bmp"), None);
        assert_eq!(extension_for("image/svg+xml"), None);
    }

    #[test]
    fn the_next_capture_follows_the_highest_one() {
        assert_eq!(next_capture_name([], "png"), "capture-1.png");
        assert_eq!(
            next_capture_name(["capture-1.png", "capture-4.jpg", "photo.png"], "png"),
            "capture-5.png"
        );
        // A gap is not reused: a deleted name may still be cached somewhere.
        assert_eq!(
            next_capture_name(["capture-2.png"], "webp"),
            "capture-3.webp"
        );
        assert_eq!(capture_number("capture-12.png"), Some(12));
        assert_eq!(capture_number("capture-.png"), None);
        assert_eq!(capture_number("capture-1a.png"), None);
        assert_eq!(capture_number("capture-3"), None);
    }

    #[test]
    fn a_link_lands_on_its_own_line() {
        let link = image_link("capture-2.png");
        assert_eq!(link, "![capture 2](attachments/capture-2.png)");
        // Middle of a line: a break before and after.
        assert_eq!(line_insertion("ab", 1, &link), format!("\n{link}\n"));
        // Start of the text.
        assert_eq!(line_insertion("ab", 0, &link), format!("{link}\n"));
        // End of a line followed by a break: nothing after.
        assert_eq!(line_insertion("ab\ncd", 2, &link), format!("\n{link}"));
        // Start of a line.
        assert_eq!(line_insertion("ab\ncd", 3, &link), format!("{link}\n"));
        // Empty text.
        assert_eq!(line_insertion("", 0, &link), format!("{link}\n"));
        // A cursor inside a character never panics.
        assert_eq!(line_insertion("é", 1, &link), format!("{link}\n"));
    }

    #[test]
    fn references_are_found_in_images_and_links() {
        let text = "Voir ![capture 1](attachments/capture-1.png) et \
                    [le log](./attachments/log.png).\n![x](attachments/capture-1.png)\n\
                    ![ailleurs](https://example.com/a.png)";
        assert_eq!(referenced_files(text), vec!["capture-1.png", "log.png"]);
        assert!(is_referenced(text, "capture-1.png"));
        assert!(!is_referenced(text, "capture-2.png"));
    }

    #[test]
    fn a_failed_upload_loses_its_line_and_a_taken_name_moves() {
        let text = "avant\n![capture 3](attachments/capture-3.png)\naprès\n";
        assert_eq!(remove_link_lines(text, "capture-3.png"), "avant\naprès\n");
        assert_eq!(
            rename_link(text, "capture-3.png", "capture-4.png"),
            "avant\n![capture 4](attachments/capture-4.png)\naprès\n"
        );
    }

    #[test]
    fn unsaved_changes_ignore_line_endings_and_trailing_space() {
        assert!(!is_dirty("a\nb", "a\r\nb\n\n"));
        assert!(is_dirty("a\nb", "a\nb c"));
        assert!(!is_dirty("", "  \n"));
        assert!(!is_dirty("café\r\n\r\n🐝", "café\n\n🐝  "));
        assert!(is_dirty("a\rb", "a\nb"));
        assert!(is_dirty("a \nb", "a\nb"));
    }

    #[test]
    fn upload_errors_map_to_their_message() {
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: String::new(),
        };
        assert_eq!(
            upload_error_key(&api("attachment_too_large")),
            "ui.description.error.too_large"
        );
        assert_eq!(
            upload_error_key(&api("task_closed")),
            "ui.description.error.closed"
        );
        assert_eq!(
            upload_error_key(&api("boom")),
            "ui.description.error.upload"
        );
        assert!(is_name_taken(&api("attachment_exists")));
        assert!(!is_name_taken(&api("task_closed")));
    }

    #[test]
    fn a_bmp_screenshot_becomes_a_png_and_svg_is_refused() {
        let mut bmp = Vec::new();
        image::RgbImage::from_pixel(3, 2, image::Rgb([200, 10, 10]))
            .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let ready = prepare_image("image/bmp", bmp).unwrap();
        assert_eq!(ready.media_type, "image/png");
        assert_eq!(&ready.bytes[..4], &[0x89, b'P', b'N', b'G']);
        assert_eq!(
            prepare_image("image/svg+xml", b"<svg/>".to_vec()),
            Err("ui.description.error.type")
        );
        assert_eq!(
            prepare_image("image/bmp", b"nope".to_vec()),
            Err("ui.description.error.unreadable")
        );
        assert_eq!(stored_name("C:/a/Été specs.md"), "-t--specs.md");
        assert_eq!(stored_name("..hidden..x"), "hidden.x");
        let taken = ["specs.md".to_owned(), "specs-2.md".to_owned()];
        assert_eq!(free_name("Specs.md", &taken), "Specs-3.md");
        assert_eq!(free_name("notes", &["notes".to_owned()]), "notes-2");
        assert_eq!(free_name("a.md", &taken), "a.md");

        let png = prepare_image("image/png", vec![1, 2, 3]).unwrap();
        assert_eq!(png.bytes, vec![1, 2, 3]);
        assert_eq!(
            prepare_image("image/png", vec![0; MAX_ATTACHMENT_BYTES + 1]),
            Err("ui.description.error.too_large")
        );
    }
}
