//! The pictures of a document an agent publishes. Its text only holds links: the files are taken
//! from the folders of the agent and kept with the documents, so that they outlive them.

use std::path::{Path, PathBuf};

use honeypot_core::pictures::{kept_file, kind_of, picture_links, with_addresses};
use sha2::{Digest as _, Sha256};

use super::own_file;
use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentId, ToolError};

const MAX_BYTES: u64 = 5 * 1024 * 1024;
const MAX_PICTURES: usize = 40;

/// A picture to keep with the documents of the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentPicture {
    /// Named after its content: two versions that show the same picture share it.
    pub file: String,
    pub bytes: Vec<u8>,
}

/// Finds the pictures `text` shows, from `folder` (the one of the draft) then from the folder the
/// agent works in. Returns the text with the addresses of the kept ones.
pub(crate) fn gather(
    ctx: &ExecutionCtx,
    agent: &AgentId,
    folders: &[PathBuf],
    text: &str,
) -> Result<(String, Vec<DocumentPicture>), ToolError> {
    let kept = ctx.folder.document_pictures();
    let mut pictures: Vec<DocumentPicture> = Vec::new();
    let mut found: Vec<(String, String)> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    for link in picture_links(text) {
        let address = link.address(text);
        let is_done = found.iter().any(|(known, _)| known == address);
        let is_there = kept_file(address).is_some_and(|file| kept.join(file).is_file());
        if is_done || is_there || is_web(address) {
            continue;
        }
        match read(ctx, agent, folders, address) {
            Ok(picture) => {
                found.push((address.to_owned(), picture.file.clone()));
                if !pictures.iter().any(|known| known.file == picture.file) {
                    pictures.push(picture);
                }
            }
            Err(why) => refused.push(format!("- `{address}`: {why}")),
        }
    }
    if pictures.len() > MAX_PICTURES {
        refused.push(format!(
            "- {} pictures, {MAX_PICTURES} at most",
            pictures.len()
        ));
    }
    if !refused.is_empty() {
        return Err(ToolError::invalid(format!(
            "not published, the user would not see these pictures:\n{}\nWrite each one beside the \
             draft (PNG, JPEG, GIF or WebP, 5 MB at most) and link it by its name, or take the \
             link out.",
            refused.join("\n")
        )));
    }
    let text = with_addresses(text, &|address| {
        let (_, file) = found.iter().find(|(known, _)| known == address)?;
        Some(format!("{}{file}", honeypot_core::pictures::KEPT))
    });
    Ok((text, pictures))
}

fn is_web(address: &str) -> bool {
    let start = address.to_ascii_lowercase();
    start.starts_with("https://") || start.starts_with("http://")
}

fn read(
    ctx: &ExecutionCtx,
    agent: &AgentId,
    folders: &[PathBuf],
    address: &str,
) -> Result<DocumentPicture, String> {
    if address.starts_with("data:") {
        return Err("write the picture in a file".to_owned());
    }
    // As written first: a name may hold a `%`.
    let names = [address.to_owned(), decoded(address)];
    let path = folders
        .iter()
        .flat_map(|folder| names.iter().map(move |name| folder.join(name)))
        .find(|path| path.is_file())
        .ok_or("there is no such file")?;
    let real = own_file(ctx, agent, &path).map_err(|e| e.message)?;
    picture(&real)
}

fn picture(path: &Path) -> Result<DocumentPicture, String> {
    let size = path.metadata().map_err(|e| e.to_string())?.len();
    if size > MAX_BYTES {
        return Err("it is over 5 MB".to_owned());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let (extension, _) = kind_of(&bytes).ok_or("it is not a PNG, JPEG, GIF or WebP picture")?;
    let hash = format!("{:x}", Sha256::digest(&bytes));
    Ok(DocumentPicture {
        file: format!("{}.{extension}", &hash[..32]),
        bytes,
    })
}

/// `my%20menu.png` as the name of a file.
fn decoded(address: &str) -> String {
    let mut out = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, after @ ..] = rest {
        let code = (*first == b'%')
            .then(|| std::str::from_utf8(after.get(..2)?).ok())
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        out.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(out).unwrap_or_else(|_| address.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_decoded_like_an_address() {
        assert_eq!(decoded("my%20menu%C3%A9.png"), "my menué.png");
        assert_eq!(decoded("100%.png"), "100%.png");
        assert_eq!(decoded("%ff.png"), "%ff.png");
    }

    #[test]
    fn a_picture_is_named_after_its_content() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.jpg");
        std::fs::write(&file, b"\x89PNG\r\n\x1a\nrest").unwrap();
        let read = picture(&file).unwrap();
        assert!(
            honeypot_core::pictures::is_kept_name(&read.file),
            "{}",
            read.file
        );
        assert!(read.file.ends_with(".png"), "its bytes tell its type");
        std::fs::write(&file, "<svg/>").unwrap();
        assert!(picture(&file).is_err());
    }
}
