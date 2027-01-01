//! What a route knows of the phone that calls it, and how it asks the service: on a thread that may
//! block and that speaks the language of the phone.

use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{FromRequest, FromRequestParts, Path, Request};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::IntoResponse;
use honeypot_client::{ClientError, ClientResult};
use honeypot_core::answered::DeviceRef;
use honeypot_core::mobile::MobileDevice;
use honeypot_core::sent::is_message_id;
use honeypot_i18n::use_locale_here;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::watch;

use crate::gateway::Gateway;
use crate::guard::Lang;
pub(crate) use crate::pc::Pc;
use crate::pc::no_longer_paired;
use crate::refusal::{Answer, Refusal};
use crate::routes::Phone;
use honeypot_store::secret;

/// A paired phone. Only the routes behind `guard::paired` can extract it.
#[derive(Clone)]
pub(crate) struct Caller {
    pub gateway: Gateway,
    pub device: MobileDevice,
    pub lang: Lang,
    closing: watch::Receiver<bool>,
}

/// A service that is not there says so at once. Later than this, the call left and its answer was
/// lost: it may have been done.
const LEFT_AFTER: Duration = Duration::from_secs(10);
/// To send the body of a request: four pictures over a slow network, or a pairing code.
const BODY_OF_A_PHONE: Duration = Duration::from_secs(5 * 60);
const BODY_OF_ANYONE: Duration = Duration::from_secs(10);
/// The code of a write nobody knows the end of.
pub(crate) const NOT_CONFIRMED: &str = "not_confirmed";
/// The code of a message whose pictures arrived, and not its text.
pub(crate) const PARTLY_SENT: &str = "partly_sent";

impl Caller {
    /// Its body took time to come, the call waited for a thread, or read a lot first: the phone
    /// may have been revoked since the door let it in, and the door may be closing.
    fn still_welcome(&self) -> ClientResult<()> {
        if !self.gateway.0.devices.contains(&self.device.id) {
            return Err(no_longer_paired());
        }
        if *self.closing.borrow() {
            return Err(ClientError::Unavailable("the door closes".into()));
        }
        Ok(())
    }

    /// Asks the service something.
    pub async fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<T> {
        let caller = self.clone();
        tokio::task::spawn_blocking(move || {
            caller.still_welcome()?;
            let _speak = use_locale_here(caller.lang.0);
            let client = caller
                .gateway
                .0
                .client()
                .ok_or_else(Refusal::service_down)?;
            let device = DeviceRef {
                id: caller.device.id.as_str().into(),
                name: caller.device.name.clone(),
            };
            let _hide = crate::paths::hide_here(client.clone());
            let start = Instant::now();
            let check = || caller.still_welcome();
            let pc = Pc::new(&*client, &check, device);
            let result = work(&pc);
            tracing::debug!(
                reads = pc.reads.get(),
                elapsed_ms = start.elapsed().as_millis() as u64,
                "mobile service calls"
            );
            result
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
        let sure = move |pc: &Pc<'_>| {
            Ok(work(pc).map_err(|refusal| {
                let lost = refusal.code == "service_down"
                    && (pc.changed() || start.elapsed() >= LEFT_AFTER);
                if pc.wrote() && (lost || refusal.code == "internal") {
                    not_confirmed()
                } else {
                    refusal
                }
            }))
        };
        match self.ask(sure).await {
            Ok(done) => done,
            // The work broke off, nobody knows where.
            Err(refusal) if refusal.code == "internal" => Err(not_confirmed()),
            Err(refusal) => Err(refusal),
        }
    }

    /// [`Self::act`], once for each `key`. `what` is done with the body `print` comes from.
    pub async fn act_once<T: Serialize + Send + 'static>(
        &self,
        what: &str,
        print: &str,
        key: &str,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<Value> {
        self.once(what, print, key, false, work).await
    }

    /// [`Self::act_once`] for a message whose key goes down to the service, which writes it in its
    /// journal: when nobody knows how the call ended, the same key may ask again.
    pub async fn act_lasting<T: Serialize + Send + 'static>(
        &self,
        what: &str,
        print: &str,
        key: &str,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<Value> {
        self.once(what, print, key, is_message_id(key), work).await
    }

    async fn once<T: Serialize + Send + 'static>(
        &self,
        what: &str,
        print: &str,
        key: &str,
        lasting: bool,
        work: impl FnOnce(&Pc<'_>) -> Answer<T> + Send + 'static,
    ) -> Answer<Value> {
        let caller = self.clone();
        let call = async move {
            let done = caller.act(work).await?;
            serde_json::to_value(done).map_err(|error| Refusal::internal(&error))
        };
        (self.gateway.0.once)
            .run(
                &self.device.id,
                key,
                &format!("{what} {print}"),
                lasting,
                call,
            )
            .await
    }
}

fn not_confirmed() -> Refusal {
    Refusal::new(StatusCode::CONFLICT, NOT_CONFIRMED)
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

pub(crate) async fn bytes_of<S: Send + Sync>(request: Request, state: &S) -> Answer<Bytes> {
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

pub(crate) fn parsed<T: DeserializeOwned>(bytes: &[u8]) -> Answer<T> {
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
    use std::sync::Arc;

    use honeypot_client::board::{BoardClient, NewTask};
    use honeypot_client::mock::MockClient;
    use honeypot_core::mobile::MobileChannel;

    use crate::devices::Devices;
    use honeypot_gate::DeviceLog;

    struct NoLog;

    impl DeviceLog for NoLog {
        fn paired(&self, _: &MobileDevice) {}
        fn revoked(&self, _: &MobileDevice) {}
    }

    /// A paired phone, its door, and the PC behind.
    fn phone() -> (Caller, watch::Sender<bool>, Arc<MockClient>) {
        let pc = Arc::new(MockClient::new());
        let gateway = Gateway::new(pc.clone(), Devices::in_memory(), Box::new(NoLog), "test");
        let (device, _) = gateway.pair("Phone", MobileChannel::Lan).expect("paired");
        let (stop, closing) = watch::channel(false);
        let caller = Caller {
            gateway,
            device,
            lang: Lang("en"),
            closing,
        };
        (caller, stop, pc)
    }

    /// Reads, lets something happen, then adds a task.
    async fn add_after(caller: &Caller, meanwhile: impl FnOnce() + Send + 'static) -> String {
        let done = caller.act(move |pc| {
            pc.board()?;
            meanwhile();
            Ok(pc.add_task(NewTask {
                title: "too late".into(),
                ..NewTask::default()
            })?)
        });
        done.await.map_or_else(|no| no.code, |_| "added".into())
    }

    #[tokio::test]
    async fn what_was_let_in_asks_again_right_before_it_changes_something() {
        let (caller, stop, pc) = phone();
        let tasks = || pc.board().expect("board").len();
        let before = tasks();
        let (gateway, id) = (caller.gateway.clone(), caller.device.id.clone());
        let revoked = add_after(&caller, move || {
            assert!(gateway.revoke(&id).expect("written"));
        });
        assert_eq!((revoked.await.as_str(), tasks()), ("not_paired", before));
        drop(stop);

        let (caller, stop, pc) = phone();
        let closed = add_after(&caller, move || stop.send(true).expect("open"));
        assert_eq!(closed.await, "service_down");
        assert_eq!(pc.board().expect("board").len(), before);

        let (caller, _stop, pc) = phone();
        assert_eq!(add_after(&caller, || ()).await, "added");
        assert_eq!(pc.board().expect("board").len(), before + 1);
    }

    #[tokio::test]
    async fn only_a_change_that_left_may_have_been_done() {
        let (caller, _stop, _pc) = phone();
        let broken = |write: bool| {
            caller.act(move |pc| {
                if write {
                    let _ = pc.add_task(NewTask::default());
                }
                Err::<(), _>(Refusal::internal(&"unreadable"))
            })
        };
        let code = |done: Answer<()>| done.expect_err("refused").code;
        assert_eq!(code(broken(false).await), "internal");
        assert_eq!(code(broken(true).await), NOT_CONFIRMED);
        let panics = caller.act(|_| -> Answer<()> { panic!("on purpose") }).await;
        assert_eq!(code(panics), NOT_CONFIRMED);
    }

    #[tokio::test]
    async fn a_door_that_closes_between_two_changes_does_not_say_nothing_was_done() {
        let (caller, stop, pc) = phone();
        let before = pc.board().expect("board").len();
        let done = caller.act(move |pc| {
            pc.add_task(NewTask::default())?;
            stop.send(true).expect("open");
            Ok(pc.add_task(NewTask::default())?)
        });
        assert_eq!(done.await.expect_err("refused").code, NOT_CONFIRMED);
        assert_eq!(pc.board().expect("board").len(), before + 1);
    }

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
