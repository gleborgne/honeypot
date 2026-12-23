//! Pictures in what a tool gave back: a screenshot, a drawing.
//!
//! Harnesses write them in different shapes, always an object with `type: image`: Claude Code
//! puts the bytes in `source.data`, MCP and ACP in `data`. [`take`] moves them out of the
//! output, so that what remains is only text. The declared type is not trusted: the first bytes
//! say what a picture is.

use std::io::Read;
use std::path::{Component, Path, Prefix};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::ImageInput;

/// Largest picture kept, in bytes. A screenshot of a whole screen or a generated picture goes
/// well over what a human may send.
pub const MAX_PICTURE_BYTES: usize = 20 * 1024 * 1024;

/// What replaces the bytes of a picture that cannot be kept.
const LEFT_OUT: &str = "[…]";

/// Moves the pictures out of `output`, in order. The rest of the output is left as it was.
pub fn take(output: &mut Value) -> Vec<ImageInput> {
    let mut found = Vec::new();
    if visit(output, &mut found) {
        // Not `null`, which would read as "no result yet".
        *output = json!([]);
    }
    found
}

/// Whether `output` holds something [`take`] would look at.
pub(crate) fn has_picture(output: &Value) -> bool {
    match output {
        Value::Array(items) => items.iter().any(has_picture),
        Value::Object(fields) => bytes_of(output).is_some() || fields.values().any(has_picture),
        _ => false,
    }
}

/// True when `value` was only a picture, now in `found`.
fn visit(value: &mut Value, found: &mut Vec<ImageInput>) -> bool {
    if let Some(data) = bytes_of(value) {
        if let Some(image) = decode(data) {
            found.push(image);
            return true;
        }
        tracing::warn!(size = data.len(), "a picture of a tool result is not kept");
        leave_out(value);
        return false;
    }
    match value {
        Value::Array(items) => {
            items.retain_mut(|item| !visit(item, found));
            false
        }
        Value::Object(fields) => {
            let before = fields.len();
            fields.retain(|_, field| !visit(field, found));
            // The envelope of ACP: `{type: content, content: {type: image…}}`.
            fields.len() < before && fields.keys().all(|key| key == "type")
        }
        _ => false,
    }
}

/// The base64 text of a picture block.
fn bytes_of(value: &Value) -> Option<&str> {
    if value.get("type")? != "image" {
        return None;
    }
    value
        .pointer("/source/data")
        .or_else(|| value.get("data"))?
        .as_str()
}

fn leave_out(value: &mut Value) {
    for place in ["/source/data", "/data"] {
        if let Some(data) = value.pointer_mut(place) {
            *data = json!(LEFT_OUT);
        }
    }
}

fn decode(data: &str) -> Option<ImageInput> {
    if data.len() / 4 * 3 > MAX_PICTURE_BYTES + 3 {
        return None;
    }
    from_bytes(STANDARD.decode(data).ok()?)
}

fn from_bytes(data: Vec<u8>) -> Option<ImageInput> {
    let media_type = media_type(&data)?.to_owned();
    (data.len() <= MAX_PICTURE_BYTES).then_some(ImageInput { media_type, data })
}

/// What a file is, from its first bytes; one of [`crate::IMAGE_MEDIA_TYPES`].
fn media_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// The picture block of a file an agent wrote on this computer; `None` when it is not a
/// picture. A network path is refused: opening one would sign in to the server it names.
pub(crate) fn block_of_file(path: &Path) -> Option<Value> {
    if !is_local(path) {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    file.take(MAX_PICTURE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    let image = from_bytes(data)?;
    Some(json!({"type": "image", "mimeType": image.media_type, "data": image.base64()}))
}

fn is_local(path: &Path) -> bool {
    let network = match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        _ => false,
    };
    path.is_absolute() && !network
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    #[test]
    fn pictures_leave_the_output_in_every_shape() {
        let data = STANDARD.encode(PNG);
        let claude = json!({"type": "image",
            "source": {"type": "base64", "media_type": "image/webp", "data": data}});
        let mcp = json!({"type": "image", "data": data, "mimeType": "image/png"});
        let text = json!({"type": "text", "text": "done"});
        for (mut output, rest) in [
            (json!([text, claude]), json!([text])),
            (json!({"content": [mcp, text]}), json!({"content": [text]})),
            (json!([{"type": "content", "content": mcp}]), json!([])),
            (mcp.clone(), json!([])),
        ] {
            assert!(has_picture(&output));
            let found = take(&mut output);
            assert_eq!(found.len(), 1);
            // The bytes say what it is, not the label.
            assert_eq!(found[0].media_type, "image/png");
            assert_eq!(found[0].data, PNG);
            assert_eq!(output, rest);
        }
    }

    #[test]
    fn what_is_not_a_picture_stays() {
        let mut output = json!({"type": "text", "data": "x", "n": [1, null]});
        let before = output.clone();
        assert!(take(&mut output).is_empty());
        assert_eq!(output, before);
        let mut fake = json!([{"type": "image", "data": STANDARD.encode("<svg/>")}]);
        assert!(take(&mut fake).is_empty());
        assert_eq!(fake, json!([{"type": "image", "data": LEFT_OUT}]));
    }

    #[test]
    fn only_a_local_picture_file_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let (picture, text) = (dir.path().join("a.jpg"), dir.path().join("b.png"));
        std::fs::write(&picture, PNG).unwrap();
        std::fs::write(&text, "secret").unwrap();
        let mut block = block_of_file(&picture).unwrap();
        assert_eq!(take(&mut block)[0].data, PNG);
        assert!(block_of_file(&text).is_none());
        assert!(block_of_file(dir.path()).is_none());
        assert!(block_of_file(Path::new("a.png")).is_none());
        #[cfg(windows)]
        assert!(!is_local(Path::new(r"\\server\share\a.png")));
        #[cfg(windows)]
        assert!(!is_local(Path::new("//server/share/a.png")));
    }
}
