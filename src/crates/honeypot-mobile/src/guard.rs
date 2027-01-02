//! What every request goes through, whatever its route: the right address, the right origin, the
//! right kind of body, then the headers of the answer and the sentence of a refusal.

use axum::extract::{Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, ORIGIN, REFERRER_POLICY,
    SEC_WEBSOCKET_PROTOCOL, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Json, http};
use honeypot_core::mobile::MobileDevice;
use jiff::Timestamp;
use serde_json::json;

use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;
use honeypot_gate::Door;

/// Own files only, and no inline script: a text of an agent that ends up in the page as HTML does
/// nothing.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
    img-src 'self' blob:; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'none'; \
    form-action 'none'; frame-ancestors 'none'";

pub(crate) const EVENTS: &str = "/api/events";
/// The second half of the credential.
const KEY: HeaderName = HeaderName::from_static("x-hp-key");
/// What the gateway speaks on [`EVENTS`]. A page cannot add a header there: it offers its key as
/// another protocol, [`KEY_PROTOCOL`] before it.
pub(crate) const PROTOCOL: &str = "hp";
const KEY_PROTOCOL: &str = "key.";

/// The language of the phone, `fr` or `en`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lang(pub &'static str);

impl Lang {
    pub(crate) fn of(uri: &http::Uri) -> Self {
        let asked = uri
            .query()
            .unwrap_or_default()
            .split('&')
            .find_map(|part| part.strip_prefix("lang="));
        Self(match asked {
            Some(tag) if tag.to_ascii_lowercase().starts_with("fr") => "fr",
            _ => "en",
        })
    }
}

/// The outermost layer.
pub(crate) async fn guard(
    State(phone): State<Phone>,
    mut request: Request,
    next: Next,
) -> Response {
    let lang = Lang::of(request.uri());
    let is_api = request.uri().path().starts_with("/api/");
    request.extensions_mut().insert(lang);
    let response = match check(&phone.door, &request) {
        Ok(()) => next.run(request).await,
        Err(refusal) => refusal.into_response(),
    };
    finish(response, lang, is_api)
}

fn check(door: &Door, request: &Request) -> Answer<()> {
    let headers = request.headers();
    let forbidden = |code| Refusal::new(StatusCode::FORBIDDEN, code);
    // The address of an absolute request line counts more than `Host`: both must be right.
    let line = request.uri().authority().map(|a| a.as_str());
    if !only(headers, HOST).is_some_and(|host| door.is_host(host))
        || line.is_some_and(|line| !door.is_host(line))
    {
        return Err(forbidden("bad_host"));
    }
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    let origin = headers.contains_key(ORIGIN);
    if (origin || !reads || request.uri().path() == EVENTS)
        && !only(headers, ORIGIN).is_some_and(|origin| door.is_origin(origin))
    {
        return Err(forbidden("bad_origin"));
    }
    if !reads && !only(headers, CONTENT_TYPE).is_some_and(is_json) {
        return Err(Refusal::new(StatusCode::BAD_REQUEST, "not_json"));
    }
    Ok(())
}

/// The value of a header sent exactly once.
fn only(headers: &HeaderMap, name: HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    value.to_str().ok()
}

fn is_json(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default();
    kind.trim().eq_ignore_ascii_case("application/json")
}

/// The layer of the routes that need a paired phone. It runs before the body is read.
pub(crate) async fn paired(
    State(phone): State<Phone>,
    mut request: Request,
    next: Next,
) -> Result<Response, Refusal> {
    let device = device_of(&phone, &request).ok_or_else(Refusal::not_paired)?;
    request.extensions_mut().insert(device);
    Ok(next.run(request).await)
}

/// The phone that proves itself with both halves of its credential.
fn device_of(phone: &Phone, request: &Request) -> Option<MobileDevice> {
    let headers = request.headers();
    let key = if request.uri().path() == EVENTS {
        key_offered(headers)?
    } else {
        only(headers, KEY)?
    };
    let (devices, channel) = (&phone.gateway.0.devices, phone.door.channel());
    tokens(&phone.door, headers).find_map(|token| devices.of(token, key, channel, Timestamp::now()))
}

/// The key among the protocols a page offers, beside the one that is spoken.
fn key_offered(headers: &HeaderMap) -> Option<&str> {
    let offered = only(headers, SEC_WEBSOCKET_PROTOCOL)?;
    let offered = || offered.split(',').map(str::trim);
    let mut keys = offered().filter_map(|protocol| protocol.strip_prefix(KEY_PROTOCOL));
    let key = keys.next()?;
    (keys.next().is_none() && offered().any(|protocol| protocol == PROTOCOL)).then_some(key)
}

/// The cookies of this door that came with a request.
pub(crate) fn tokens<'a>(door: &Door, headers: &'a HeaderMap) -> impl Iterator<Item = &'a str> {
    let name = door.cookie_name();
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(move |(key, _)| *key == name)
        .map(|(_, token)| token)
}

fn finish(mut response: Response, lang: Lang, is_api: bool) -> Response {
    let status = response.status();
    let refusal = response.extensions_mut().remove::<Refusal>().or_else(|| {
        // A refusal of the framework itself, in English and without a code.
        let failed = is_api && (status.is_client_error() || status.is_server_error());
        failed.then(|| match status {
            StatusCode::NOT_FOUND => Refusal::not_found(),
            StatusCode::PAYLOAD_TOO_LARGE => Refusal::too_large(),
            _ if status.is_client_error() => Refusal::bad_request(),
            _ => Refusal::internal(&status),
        })
    });
    if let Some(refusal) = refusal {
        let body = json!({ "error": refusal.body(lang.0) });
        response = (refusal.status, Json(body)).into_response();
    }
    let headers = response.headers_mut();
    let mut set = |name: HeaderName, value: &'static str| {
        headers.insert(name, HeaderValue::from_static(value));
    };
    set(CONTENT_SECURITY_POLICY, POLICY);
    set(X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(REFERRER_POLICY, "no-referrer");
    set(X_FRAME_OPTIONS, "DENY");
    set(
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    );
    if is_api {
        set(CACHE_CONTROL, "no-store");
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_french_or_english() {
        let of = |uri: &str| Lang::of(&uri.parse().expect("uri")).0;
        assert_eq!(of("/api/board?lang=fr"), "fr");
        assert_eq!(of("/api/board?x=1&lang=fr-FR"), "fr");
        assert_eq!(of("/api/board?lang=en"), "en");
        assert_eq!(of("/api/board?lang=../../x"), "en");
        assert_eq!(of("/api/board"), "en");
    }

    #[test]
    fn the_key_of_a_live_connection_comes_beside_the_protocol() {
        let key = |offered: &str| {
            let mut headers = HeaderMap::new();
            let value = HeaderValue::from_str(offered).expect("value");
            headers.insert(SEC_WEBSOCKET_PROTOCOL, value);
            key_offered(&headers).map(str::to_owned)
        };
        assert_eq!(key("hp, key.abc"), Some("abc".into()));
        assert_eq!(key("key.abc,hp"), Some("abc".into()));
        for offered in ["hp", "key.abc", "hp, key.abc, key.def", "hp, abc", ""] {
            assert_eq!(key(offered), None, "{offered}");
        }
    }

    #[test]
    fn a_body_is_json_or_nothing() {
        assert!(is_json("application/json") && is_json("Application/JSON; charset=utf-8"));
        for other in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "application/jsonp",
            "",
        ] {
            assert!(!is_json(other), "{other}");
        }
    }
}
