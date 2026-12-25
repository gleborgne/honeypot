//! The pictures a phone sends and reads. Their type is read in their bytes, never believed.

use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use honeypot_client::api::NO_PROJECT;
use honeypot_client::{AttachmentSource, ImageAttachment};
use honeypot_core::TaskId;

use crate::caller::{Caller, Names, Pc};
use crate::dto::{ImageBody, ImageLink};
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;

/// The limits of the engine (`honeypot_engine::messages`), said before the message leaves.
pub(crate) const MAX_IMAGES: usize = 4;
const MAX_BYTES: usize = 5 * 1024 * 1024;

pub(crate) fn read(images: Vec<ImageBody>) -> Answer<Vec<ImageAttachment>> {
    if images.len() > MAX_IMAGES {
        let refusal = Refusal::new(StatusCode::BAD_REQUEST, "too_many_images");
        return Err(refusal.with("max", MAX_IMAGES));
    }
    images.into_iter().map(read_one).collect()
}

fn read_one(image: ImageBody) -> Answer<ImageAttachment> {
    if image.data.len() > MAX_BYTES.div_ceil(3) * 4 {
        return Err(Refusal::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "image_too_large",
        ));
    }
    let not_an_image = || Refusal::new(StatusCode::BAD_REQUEST, "bad_image");
    let bytes = (BASE64_STANDARD.decode(&image.data)).map_err(|_| not_an_image())?;
    if bytes.len() > MAX_BYTES {
        return Err(Refusal::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "image_too_large",
        ));
    }
    if media_type_of(&bytes) != Some(image.media_type.as_str()) {
        return Err(not_an_image());
    }
    let name: String = (image.name.chars())
        .filter(|c| !crate::visible::is_hidden(*c) && !matches!(c, '/' | '\\'))
        .take(100)
        .collect();
    Ok(ImageAttachment {
        name,
        media_type: image.media_type,
        bytes,
    })
}

/// The type its first bytes tell, among those every harness reads.
fn media_type_of(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// Whether a file of a message may be shown as a picture, by its name.
pub(crate) fn is_picture(file: &str) -> bool {
    let extension = file.rsplit_once('.').map(|(_, end)| end);
    let extension = extension.unwrap_or_default().to_ascii_lowercase();
    matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp")
}

pub(crate) fn link(kind: &str, id: &str, file: &str) -> ImageLink {
    ImageLink {
        url: format!("/api/images/{kind}/{id}/{}", encoded(file)),
        name: file.to_owned(),
    }
}

/// A file name as one part of an address.
fn encoded(file: &str) -> String {
    let mut out = String::with_capacity(file.len());
    for byte in file.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) async fn of_task(
    State(_): State<Phone>,
    caller: Caller,
    Names([id, file]): Names<2>,
) -> Answer<Response> {
    let id: TaskId = id.as_str().into();
    let find = move |pc: &Pc<'_>| {
        let project = pc.board_task(&id)?.project().cloned();
        let project = project.unwrap_or_else(|| NO_PROJECT.into());
        Ok(AttachmentSource::Task(project, id))
    };
    serve(caller, find, file).await
}

pub(crate) async fn of_run(caller: Caller, Names([id, file]): Names<2>) -> Answer<Response> {
    let source = AttachmentSource::Execution(id.as_str().into());
    serve(caller, move |_| Ok(source), file).await
}

pub(crate) async fn of_chat(caller: Caller, Names([id, file]): Names<2>) -> Answer<Response> {
    let source = AttachmentSource::Chat(id.as_str().into());
    serve(caller, move |_| Ok(source), file).await
}

async fn serve(
    caller: Caller,
    source: impl FnOnce(&Pc<'_>) -> Answer<AttachmentSource> + Send + 'static,
    file: String,
) -> Answer<Response> {
    let bytes = caller
        .ask(move |pc| Ok(pc.attachment(&source(pc)?, &file)?))
        .await?;
    // Anything else could run as a page of the gateway.
    let media_type = media_type_of(&bytes).ok_or_else(Refusal::not_found)?;
    let headers = [
        (CONTENT_TYPE, media_type),
        (CONTENT_DISPOSITION, "inline"),
        (CACHE_CONTROL, "no-store"),
    ];
    Ok((headers, bytes).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn image(media_type: &str, bytes: &[u8]) -> ImageBody {
        ImageBody {
            name: "../a\u{202e}.png".into(),
            media_type: media_type.into(),
            data: BASE64_STANDARD.encode(bytes),
        }
    }

    fn code(images: Vec<ImageBody>) -> String {
        read(images).expect_err("refused").code
    }

    #[test]
    fn a_picture_is_what_its_bytes_say() {
        let read_back = read(vec![image("image/png", PNG)]).expect("a picture");
        assert_eq!(read_back[0].bytes, PNG);
        assert_eq!(read_back[0].name, "..a.png");
        assert_eq!(code(vec![image("image/jpeg", PNG)]), "bad_image");
        assert_eq!(code(vec![image("text/html", b"<script>")]), "bad_image");
        let mut broken = image("image/png", PNG);
        broken.data = "not base64!".into();
        assert_eq!(code(vec![broken]), "bad_image");
    }

    #[test]
    fn too_many_or_too_heavy_is_refused() {
        let five = (0..5).map(|_| image("image/png", PNG)).collect();
        assert_eq!(code(five), "too_many_images");
        let mut heavy = PNG.to_vec();
        heavy.resize(MAX_BYTES + 1, 0);
        assert_eq!(code(vec![image("image/png", &heavy)]), "image_too_large");
        heavy.truncate(MAX_BYTES);
        assert!(read(vec![image("image/png", &heavy)]).is_ok());
    }

    #[test]
    fn a_name_cannot_leave_its_place_in_the_address() {
        assert_eq!(
            link("chat", "c", "a b?é.png").url,
            "/api/images/chat/c/a%20b%3F%C3%A9.png"
        );
    }
}
