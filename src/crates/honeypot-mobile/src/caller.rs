//! What a route knows of the phone that calls it, and how it asks the service: on a thread that may
//! block and that speaks the language of the phone.

use std::ops::Deref;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use honeypot_client::RemoteClient;
use honeypot_core::answered::DeviceRef;
use honeypot_core::mobile::MobileDevice;
use honeypot_i18n::use_locale_here;
use jiff::Timestamp;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::watch;

use crate::gateway::Gateway;
use crate::guard::Lang;
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;
use crate::secret;

/// A paired phone. Only the routes behind `guard::paired` can extract it.
#[derive(Clone)]
pub(crate) struct Caller {
    pub gateway: Gateway,
    pub device: MobileDevice,
    pub lang: Lang,
    closing: watch::Receiver<bool>,
}

/// The service, as one call of one phone sees it.
pub(crate) struct Pc<'a> {
    client: &'a (dyn RemoteClient + 'static),
    pub device: DeviceRef,
    pub now: Timestamp,
}

impl Deref for Pc<'_> {
    type Target = dyn RemoteClient;

    fn deref(&self) -> &Self::Target {
        self.client
    }
}

/// A service that is not there says so at once. Later than this, the call left and its answer was
/// lost: it may have been done.
const LEFT_AFTER: Duration = Duration::from_secs(10);
/// To send the body of a request: four pictures over a slow network, or a pairing code.
const BODY_OF_A_PHONE: Duration = Duration::from_secs(5 * 60);
const BODY_OF_ANYONE: Duration = Duration::from_secs(10);
/// The code of a write nobody knows the end of.
pub(crate) const NOT_CONFIRMED: &str = "not_confirmed";

impl Caller {
    /// Asks the service something.
    pub async fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<T> {
        let caller = self.clone();
        tokio::task::spawn_blocking(move || {
            // Its body took time to come, or the call waited for a thread: the phone may have been
            // revoked since the door let it in.
            if !caller.gateway.0.devices.contains(&caller.device.id) {
                return Err(Refusal::not_paired());
            }
            if *caller.closing.borrow() {
                return Err(Refusal::service_down());
            }
            let _speak = use_locale_here(caller.lang.0);
            let client = caller
                .gateway
                .0
                .client()
                .ok_or_else(Refusal::service_down)?;
            work(&Pc {
                client: &*client,
                device: DeviceRef {
                    id: caller.device.id.as_str().into(),
                    name: caller.device.name.clone(),
                },
                now: Timestamp::now(),
            })
        })
        .await
        .unwrap_or_else(|panic| Err(Refusal::internal(&panic)))
    }

    /// Has the service do something. When the answer was lost on the way, says that it may be
    /// done, so that nobody does it twice.
    pub async fn act<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<T> {
        let start = Instant::now();
        self.ask(work).await.map_err(|refusal| {
            let lost = refusal.code == "service_down" && start.elapsed() >= LEFT_AFTER;
            if lost || refusal.code == "internal" {
                Refusal::new(StatusCode::CONFLICT, NOT_CONFIRMED)
            } else {
                refusal
            }
        })
    }

    /// [`Self::act`], once for each `key`. `what` is done with the body `print` comes from.
    pub async fn act_once<T: Serialize + Send + 'static>(
        &self,
        what: &str,
        print: &str,
        key: &str,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<Value> {
        let caller = self.clone();
        let call = async move {
            let done = caller.act(work).await?;
            serde_json::to_value(done).map_err(|error| Refusal::internal(&error))
        };
        (self.gateway.0.once)
            .run(&self.device.id, key, &format!("{what} {print}"), call)
            .await
    }
}

impl FromRequestParts<Phone> for Caller {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, phone: &Phone) -> Answer<Self> {
        let device = parts.extensions.get::<MobileDevice>().cloned();
        Ok(Self {
            gateway: phone.gateway.clone(),
            device: device.ok_or_else(Refusal::not_paired)?,
            lang: parts.extensions.get().copied().unwrap_or(Lang("en")),
            closing: phone.closing.clone(),
        })
    }
}

/// A JSON body of a known shape, within the limit of its route.
pub(crate) struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Refusal;

    async fn from_request(request: Request, state: &S) -> Answer<Self> {
        parsed(&bytes_of(request, state).await?).map(Self)
    }
}

/// A [`Body`] that is done once: the same body gives the same `print`.
pub(crate) struct Keyed<T> {
    pub body: T,
    pub print: String,
}

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Keyed<T> {
    type Rejection = Refusal;

    async fn from_request(request: Request, state: &S) -> Answer<Self> {
        let bytes = bytes_of(request, state).await?;
        Ok(Self {
            body: parsed(&bytes)?,
            print: secret::sha256_hex(&bytes),
        })
    }
}

async fn bytes_of<S: Send + Sync>(request: Request, state: &S) -> Answer<Bytes> {
    let paired = request.extensions().get::<MobileDevice>().is_some();
    let time = if paired {
        BODY_OF_A_PHONE
    } else {
        BODY_OF_ANYONE
    };
    let read = tokio::time::timeout(time, Bytes::from_request(request, state)).await;
    let read = read.map_err(|_| Refusal::new(StatusCode::REQUEST_TIMEOUT, "too_slow"))?;
    read.map_err(|error| {
        if error.into_response().status() == StatusCode::PAYLOAD_TOO_LARGE {
            Refusal::too_large()
        } else {
            Refusal::bad_request()
        }
    })
}

fn parsed<T: DeserializeOwned>(bytes: &[u8]) -> Answer<T> {
    serde_json::from_slice(bytes).map_err(|_| Refusal::bad_request())
}

/// The names of an address (`/api/tasks/{id}/documents/{name}`), each one checked.
pub(crate) struct Names<const N: usize>(pub [String; N]);

impl<const N: usize, S: Send + Sync> FromRequestParts<S> for Names<N> {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Answer<Self> {
        let Path(names) = Path::<Vec<String>>::from_request_parts(parts, state)
            .await
            .map_err(|_| Refusal::not_found())?;
        if !names.iter().all(|name| is_name(name)) {
            return Err(Refusal::not_found());
        }
        names.try_into().map(Self).map_err(|_| Refusal::not_found())
    }
}

/// An id or a file name that stays where it is put in an address of the local API: never a way to
/// another route, nor out of a folder.
pub(crate) fn is_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 255
        && !name.chars().all(|c| c == '.' || c == ' ')
        && !name.contains(['/', '\\', ':', '%', '?', '#'])
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_never_a_way_somewhere_else() {
        for name in [
            "t-azure",
            "0198c5f0-aaaa",
            "plan de la vague 2.md",
            "été.png",
            "..a",
        ] {
            assert!(is_name(name), "{name}");
        }
        let long = "a".repeat(256);
        for name in [
            "", " ", ".", "..", "...", ". .", "../x", "a/b", r"a\b", "C:", "a%2fb", "a?b", "a#b",
            "a\nb", "a\0", &long,
        ] {
            assert!(!is_name(name), "{name:?}");
        }
    }
}
