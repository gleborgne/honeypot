//! Telling a phone that something waits, through the push service of its browser (RFC 8030). The
//! message is empty: neither Apple nor Google learns anything but that this phone is called. The
//! call is signed with a key made for this phone alone (VAPID, RFC 8292).

use std::time::Duration;

use axum::http::Uri;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::{SignedDuration, Timestamp};
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::json;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use honeypot_store::secret::NoRandom;

/// Longest address a browser gives.
const MAX_ENDPOINT: usize = 2048;
/// A signature lives a day at most; the clock of the PC may be a little off.
const SIGNED_FOR: SignedDuration = SignedDuration::from_hours(12);
/// A phone that was off longer than this is not told any more: the Board says it.
const KEPT_FOR: &str = "14400";
/// Push services want to know whom to write to. This is nobody: the PC of a person is not theirs
/// to contact, and the address of the person stays here.
const CONTACT: &str = "mailto:honeypot@example.com";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pushed {
    Taken,
    /// The phone no longer listens there: it is not called again.
    Gone,
    Failed(u16),
}

/// Sends the empty message. The tests have their own.
pub(crate) trait PushPost: Send + Sync + 'static {
    fn post(&self, endpoint: &str, authorization: &str) -> Result<u16, String>;
}

pub(crate) struct Https;

impl PushPost for Https {
    fn post(&self, endpoint: &str, authorization: &str) -> Result<u16, String> {
        let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier);
        let agent: Agent = Agent::config_builder()
            .user_agent("honeypot")
            .https_only(true)
            // The address was checked: another one was not.
            .max_redirects(0)
            .tls_config(tls.build())
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let request = agent
            .post(endpoint)
            .header("Authorization", authorization)
            .header("TTL", KEPT_FOR)
            .header("Urgency", "high")
            // One that was not delivered yet is replaced by the next one.
            .header("Topic", "waiting");
        // The error of `ureq` may quote the address, which is a secret of the phone.
        let failed = |_| "the push service does not answer".to_owned();
        Ok(request.send_empty().map_err(failed)?.status().as_u16())
    }
}

/// The host of an address given by a phone, when it is the one of a push service. The PC calls
/// it: a phone must not have it call anything else.
pub(crate) fn push_host(endpoint: &str) -> Option<String> {
    const HOSTS: [&str; 2] = ["fcm.googleapis.com", "updates.push.services.mozilla.com"];
    const UNDER: [&str; 2] = [".push.apple.com", ".notify.windows.com"];
    if endpoint.len() > MAX_ENDPOINT {
        return None;
    }
    let uri: Uri = endpoint.parse().ok()?;
    // Neither a port nor a name before the host.
    let host = uri.authority()?.as_str().to_ascii_lowercase();
    let known = HOSTS.contains(&host.as_str()) || UNDER.iter().any(|end| host.ends_with(end));
    let plain = host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
    (uri.scheme_str() == Some("https") && known && plain).then_some(host)
}

/// A new key, to keep.
pub(crate) fn new_key() -> Result<String, NoRandom> {
    let made = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new());
    Ok(URL_SAFE_NO_PAD.encode(made.map_err(|_| NoRandom)?.as_ref()))
}

fn pair(key: &str) -> Option<EcdsaKeyPair> {
    let bytes = URL_SAFE_NO_PAD.decode(key).ok()?;
    let random = SystemRandom::new();
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &bytes, &random).ok()
}

/// The half of a key the browser subscribes with.
pub(crate) fn public_half(key: &str) -> Option<String> {
    Some(URL_SAFE_NO_PAD.encode(pair(key)?.public_key().as_ref()))
}

fn authorization(host: &str, key: &str, now: Timestamp) -> Option<String> {
    let pair = pair(key)?;
    let claims = json!({
        "aud": format!("https://{host}"),
        "exp": (now + SIGNED_FOR).as_second(),
        "sub": CONTACT,
    });
    let part = |value: serde_json::Value| URL_SAFE_NO_PAD.encode(value.to_string());
    let words = format!(
        "{}.{}",
        part(json!({ "typ": "JWT", "alg": "ES256" })),
        part(claims)
    );
    let signed = pair.sign(&SystemRandom::new(), words.as_bytes()).ok()?;
    let signed = URL_SAFE_NO_PAD.encode(signed.as_ref());
    let public = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    Some(format!("vapid t={words}.{signed}, k={public}"))
}

/// Calls a phone.
pub(crate) fn push(post: &dyn PushPost, endpoint: &str, key: &str, now: Timestamp) -> Pushed {
    let Some(host) = push_host(endpoint) else {
        return Pushed::Gone;
    };
    let Some(authorization) = authorization(&host, key, now) else {
        return Pushed::Gone;
    };
    match post.post(endpoint, &authorization) {
        Ok(200..300) => Pushed::Taken,
        Ok(404 | 410) => Pushed::Gone,
        Ok(status) => Pushed::Failed(status),
        Err(error) => {
            tracing::warn!(%error, "a phone was not told");
            Pushed::Failed(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    #[test]
    fn only_the_push_services_of_the_browsers_are_called() {
        for known in [
            "https://web.push.apple.com/QGx",
            "https://fcm.googleapis.com/fcm/send/a:b",
            "https://updates.push.services.mozilla.com/wpush/v2/a",
            "https://wns2-par02p.notify.windows.com/w/?token=a",
        ] {
            assert!(push_host(known).is_some(), "{known}");
        }
        for other in [
            "http://web.push.apple.com/a",
            "https://127.0.0.1/a",
            "https://web.push.apple.com:8443/a",
            "https://web.push.apple.com@192.168.1.1/a",
            "https://192.168.1.1#.push.apple.com",
            "https://evil.example/.push.apple.com",
            "https://fcm.googleapis.com.evil.example/a",
            "/a",
            "",
        ] {
            assert_eq!(push_host(other), None, "{other}");
        }
    }

    #[test]
    fn a_call_is_signed_for_its_service_and_for_less_than_a_day() {
        let key = new_key().expect("key");
        let now = Timestamp::from_second(1_700_000_000).expect("now");
        let line = authorization("web.push.apple.com", &key, now).expect("signed");
        let (token, public) = line
            .strip_prefix("vapid t=")
            .and_then(|rest| rest.split_once(", k="))
            .expect("two halves");
        assert_eq!(Some(public), public_half(&key).as_deref());
        let public = URL_SAFE_NO_PAD.decode(public).expect("base64");
        assert_eq!((public.len(), public[0]), (65, 4));
        let (words, signature) = token.rsplit_once('.').expect("signature");
        let signature = URL_SAFE_NO_PAD.decode(signature).expect("base64");
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)
            .verify(words.as_bytes(), &signature)
            .expect("the signature holds");
        let claims = words.split_once('.').expect("claims").1;
        let claims = URL_SAFE_NO_PAD.decode(claims).expect("base64");
        let claims: serde_json::Value = serde_json::from_slice(&claims).expect("json");
        assert_eq!(claims["aud"], "https://web.push.apple.com");
        let left = claims["exp"].as_i64().expect("exp") - now.as_second();
        assert!(left > 0 && left < 24 * 3600);
    }
}
