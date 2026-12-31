//! Pairing, the session of a phone, and its way out.

use axum::Json;
use axum::extract::State;
use axum::http::header::SET_COOKIE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::caller::{Body, Caller};
use crate::dto::{PairBody, Paired, Session};
use crate::guard::tokens;
use crate::pairing::{Now, Wrong};
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;
use crate::visible::is_hidden;
use honeypot_gate::Door;

const ONE_YEAR: u32 = 365 * 24 * 60 * 60;
const MAX_NAME: usize = 60;

pub(crate) async fn pair(
    State(phone): State<Phone>,
    headers: HeaderMap,
    Body(body): Body<PairBody>,
) -> Answer<Response> {
    // Before the code: a name to write again must not cost the code.
    let name = clean_name(&body.name)
        .ok_or_else(|| Refusal::new(StatusCode::BAD_REQUEST, "bad_name").with("max", MAX_NAME))?;
    let (gateway, channel) = (&phone.gateway, phone.door.channel());
    (gateway.0.pairing)
        .try_code(channel, &body.code, Now::read())
        .map_err(|wrong| match wrong {
            Wrong::Closed => Refusal::new(StatusCode::FORBIDDEN, "pairing_closed"),
            Wrong::BadCode => Refusal::new(StatusCode::FORBIDDEN, "bad_code"),
            Wrong::TooMany => Refusal::new(StatusCode::TOO_MANY_REQUESTS, "too_many_tries"),
        })?;
    let (device, given) = gateway
        .pair(&name, channel)
        .map_err(|error| Refusal::internal(&error))?;
    // The same browser pairs again: its old cookie is about to be lost. The page may have lost its
    // key already, so the cookie is enough to take the old one out.
    for old in tokens(&phone.door, &headers) {
        if let Some(id) = gateway.0.devices.id_of_token(old, channel)
            && let Err(error) = gateway.revoke(&id)
        {
            tracing::warn!(%error, "the former pairing of a phone was not forgotten");
        }
    }
    let cookie = cookie(&phone.door, &given.token, ONE_YEAR);
    let paired = Paired {
        session: session_of(&phone, device.name),
        key: given.key,
    };
    Ok(([(SET_COOKIE, cookie)], Json(paired)).into_response())
}

pub(crate) async fn session(State(phone): State<Phone>, caller: Caller) -> Json<Session> {
    Json(session_of(&phone, caller.device.name))
}

/// Leaves the cookie, which opens nothing any more: this answer may come after another tab paired
/// again, and must not take the new one away.
pub(crate) async fn unpair(State(phone): State<Phone>, caller: Caller) -> Answer<StatusCode> {
    phone
        .gateway
        .revoke(&caller.device.id)
        .map_err(|error| Refusal::internal(&error))?;
    Ok(StatusCode::NO_CONTENT)
}

fn session_of(phone: &Phone, device_name: String) -> Session {
    Session {
        device_name,
        secure: phone.door.is_secure(),
        version: phone.gateway.0.version.clone(),
    }
}

fn cookie(door: &Door, token: &str, seconds: u32) -> String {
    let name = door.cookie_name();
    let secure = if door.is_secure() { "; Secure" } else { "" };
    format!("{name}={token}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}")
}

/// One line, short enough for the list of phones on the PC.
fn clean_name(name: &str) -> Option<String> {
    let words: Vec<&str> = name.split_whitespace().collect();
    let name = words.join(" ");
    let ok = !name.is_empty()
        && name.chars().count() <= MAX_NAME
        // A mark that turns the direction of the text could make a name lie about another one.
        && !name.chars().any(is_hidden);
    ok.then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cookie_is_out_of_reach_of_scripts_and_other_sites() {
        let lan = Door::lan("127.0.0.1:7422".parse().expect("address"));
        assert_eq!(
            cookie(&lan, "tok", 5),
            "hp=tok; Path=/; Max-Age=5; HttpOnly; SameSite=Strict"
        );
        let tailscale = Door::tailscale("pc.ts.net:7443");
        assert_eq!(
            cookie(&tailscale, "tok", 5),
            "__Host-hp=tok; Path=/; Max-Age=5; HttpOnly; SameSite=Strict; Secure"
        );
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(clean_name("  Pixel  de Léa "), Some("Pixel de Léa".into()));
        assert_eq!(clean_name(&"é".repeat(60)), Some("é".repeat(60)));
        for name in ["", "  ", "a\u{202e}b", "a\u{7}b", &"é".repeat(61)] {
            assert_eq!(clean_name(name), None, "{name:?}");
        }
    }
}
