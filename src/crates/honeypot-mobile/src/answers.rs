//! How much of an answer goes to the phone: nothing when it has it, the difference when it holds an
//! older one (`honeypot_api::patch`), all of it otherwise, and always squeezed. A phone may be on a
//! network that carries a few kilobytes a second, paid by the byte.

use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::sync::{Mutex, OnceLock};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Request, State};
use axum::http::header::{
    ACCEPT_ENCODING, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, ETAG,
    IF_NONE_MATCH, VARY,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use flate2::Compression;
use flate2::write::GzEncoder;
use honeypot_api::patch;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::refusal::Refusal;
use crate::routes::Phone;

/// The page applies patches: it says so in each read, and the answer that is one says from what.
pub(crate) const PATCH: HeaderName = HeaderName::from_static("x-hp-patch");

/// What the phones may still hold, all together.
const KEPT: usize = 24 * 1024 * 1024;
/// An answer that is not worth a comparison, nor a compression.
const SMALL: usize = 1024;
/// Too long to be kept: a big difference between files, which seldom changes by little.
const LARGE: usize = 2 * 1024 * 1024;

/// The last answers given, by their tag. A tag says all of the content: two phones that read the
/// same thing share it, and one that was answered something else has another tag.
#[derive(Default)]
pub(crate) struct Given(Mutex<Answers>);

#[derive(Default)]
struct Answers {
    bytes: usize,
    /// The one used last comes last.
    last: VecDeque<(String, Bytes)>,
}

impl Given {
    fn keep(&self, tag: &str, body: &Bytes) {
        if body.len() > LARGE || self.find(tag).is_some() {
            return;
        }
        let mut answers = self.0.lock().unwrap_or_else(|p| p.into_inner());
        answers.bytes += body.len();
        answers.last.push_back((tag.to_owned(), body.clone()));
        while answers.bytes > KEPT
            && let Some((_, oldest)) = answers.last.pop_front()
        {
            answers.bytes -= oldest.len();
        }
    }

    fn find(&self, tag: &str) -> Option<Bytes> {
        let mut answers = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let at = answers.last.iter().position(|(known, _)| known == tag)?;
        let found = answers.last.remove(at)?;
        let body = found.1.clone();
        answers.last.push_back(found);
        Some(body)
    }
}

pub(crate) fn tag_of(body: &[u8]) -> String {
    let print: String = Sha256::digest(body)[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("\"{print}\"")
}

/// The layer of what a paired phone reads. The view is worked out, and the phone checked, before
/// anything is compared.
pub(crate) async fn only_what_changed(
    State(phone): State<Phone>,
    request: Request,
    next: Next,
) -> Response {
    let reads = request.method() == Method::GET;
    let known = header(request.headers(), &IF_NONE_MATCH);
    let patches = request.headers().contains_key(PATCH);
    let response = next.run(request).await;
    let json = header(response.headers(), &CONTENT_TYPE)
        .is_some_and(|kind| kind.starts_with("application/json"));
    if !reads || !json || response.status() != StatusCode::OK {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) => body,
        Err(error) => return Refusal::internal(&error).into_response(),
    };
    let tag = tag_of(&body);
    if let Ok(tag) = tag.parse() {
        parts.headers.insert(ETAG, tag);
    }
    parts.headers.remove(CONTENT_LENGTH);
    if known.as_deref() == Some(&*tag) {
        parts.status = StatusCode::NOT_MODIFIED;
        return Response::from_parts(parts, Body::empty());
    }
    let given = &phone.gateway.0.given;
    given.keep(&tag, &body);
    let patch = match known.filter(|_| patches && body.len() > SMALL) {
        Some(known) => {
            let old = given.find(&known);
            let (known, new) = (known.clone(), body.clone());
            let compared =
                tokio::task::spawn_blocking(move || Some((known, between(&old?, &new)?)));
            compared.await.ok().flatten()
        }
        None => None,
    };
    let Some((base, patch)) = patch else {
        return Response::from_parts(parts, Body::from(body));
    };
    if let Ok(base) = base.parse() {
        parts.headers.insert(PATCH, base);
    }
    Response::from_parts(parts, Body::from(patch))
}

/// `None` when the whole answer is as short.
fn between(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
    let (old, whole) = (serde_json::from_slice(old).ok()?, new.len());
    let new: Value = serde_json::from_slice(new).ok()?;
    let patch = serde_json::to_vec(&patch::diff(&old, &new)?).ok()?;
    (patch.len() < whole * 3 / 4).then_some(patch)
}

/// A file whose name says nothing of its content: the browser keeps it, and asks each time whether
/// it is still the right one.
async fn only_if_new(response: Response, known: Option<String>) -> Response {
    if response.status() != StatusCode::OK || response.headers().contains_key(ETAG) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) => body,
        Err(error) => return Refusal::internal(&error).into_response(),
    };
    // Weak: the same one, squeezed or not.
    let tag = format!("W/{}", tag_of(&body));
    if let Ok(tag) = tag.parse() {
        parts.headers.insert(ETAG, tag);
    }
    if known == Some(tag) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(body))
}

/// A layer around everything, the files of the page too.
pub(crate) async fn squeezed(request: Request, next: Next) -> Response {
    let accepts = header(request.headers(), &ACCEPT_ENCODING)
        .is_some_and(|kinds| kinds.split(',').any(|kind| kind.trim().starts_with("gzip")));
    // Its name holds a print of its content: squeezed once for all.
    let file =
        (request.uri().path().starts_with("/assets/")).then(|| request.uri().path().to_owned());
    let known = header(request.headers(), &IF_NONE_MATCH);
    let response = match next.run(request).await {
        plain if header(plain.headers(), &CACHE_CONTROL).as_deref() == Some("no-cache") => {
            only_if_new(plain, known).await
        }
        response => response,
    };
    let worth = header(response.headers(), &CONTENT_TYPE).is_some_and(|kind| {
        let kind = kind.split(';').next().unwrap_or_default();
        kind.starts_with("text/")
            || matches!(
                kind,
                "application/json" | "application/manifest+json" | "image/svg+xml" | "font/ttf"
            )
    });
    if !accepts
        || !worth
        || response.status() != StatusCode::OK
        || response.headers().contains_key(CONTENT_ENCODING)
    {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) if body.len() >= SMALL => body,
        Ok(body) => return Response::from_parts(parts, Body::from(body)),
        Err(error) => return Refusal::internal(&error).into_response(),
    };
    let whole = body.clone();
    let small = tokio::task::spawn_blocking(move || match file {
        Some(file) => squeezed_file(file, &body),
        None => squeeze(&body, Compression::new(5)),
    });
    let Ok(Some(small)) = small.await else {
        return Response::from_parts(parts, Body::from(whole));
    };
    let headers = &mut parts.headers;
    headers.remove(CONTENT_LENGTH);
    headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    headers.insert(VARY, HeaderValue::from_static("accept-encoding"));
    Response::from_parts(parts, Body::from(small))
}

fn squeeze(body: &[u8], level: Compression) -> Option<Bytes> {
    let mut gzip = GzEncoder::new(Vec::with_capacity(body.len() / 3), level);
    gzip.write_all(body).ok()?;
    let small = gzip.finish().ok()?;
    (small.len() < body.len()).then(|| small.into())
}

fn squeezed_file(file: String, body: &[u8]) -> Option<Bytes> {
    static FILES: OnceLock<Mutex<HashMap<String, Option<Bytes>>>> = OnceLock::new();
    let files = FILES.get_or_init(Mutex::default);
    let kept = || files.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(known) = kept().get(&file) {
        return known.clone();
    }
    let small = squeeze(body, Compression::best());
    // Only names of the page come here: a file that does not exist is not a 200.
    kept().insert(file, small.clone());
    small
}

fn header(headers: &HeaderMap, name: &HeaderName) -> Option<String> {
    Some(headers.get(name)?.to_str().ok()?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answers_kept_never_take_more_than_their_share() {
        let given = Given::default();
        let body = |n: usize| Bytes::from(vec![b'0' + (n % 10) as u8; LARGE - n]);
        for n in 0..30 {
            given.keep(&n.to_string(), &body(n));
            // Used all the time: it stays.
            assert!(given.find("0").is_some());
        }
        let answers = given.0.lock().expect("answers");
        assert!(answers.bytes <= KEPT);
        let held: usize = answers.last.iter().map(|(_, body)| body.len()).sum();
        assert_eq!(held, answers.bytes);
        drop(answers);
        assert!(given.find("29").is_some() && given.find("1").is_none());
        given.keep("huge", &Bytes::from(vec![0; LARGE + 1]));
        assert!(given.find("huge").is_none());
    }

    #[test]
    fn a_patch_as_long_as_the_answer_is_not_sent() {
        assert_eq!(between(b"[1,2,3]", b"[4,5,6]"), None);
        let long = "a".repeat(500);
        let (old, new) = (format!("[\"{long}\"]"), format!("[\"{long}b\"]"));
        let patch = between(old.as_bytes(), new.as_bytes()).expect("a patch");
        assert!(patch.len() < 40);
        assert_eq!(between(b"not json", b"[1]"), None);
    }
}
