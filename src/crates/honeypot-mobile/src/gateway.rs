//! The gateway: what every door shares (the phones, the pairing window, the live updates), and the
//! listeners.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use honeypot_client::RemoteClient;
use honeypot_core::mobile::{MobileChannel, MobileDevice, MobilePairing};
use honeypot_gate::{DeviceLog, Door};
use honeypot_store::secret;
use jiff::Timestamp;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::answers::Given;
use crate::connections::{self, Limits};
use crate::devices::{Credential, Devices, DevicesError};
use crate::live::{self, Signal};
use crate::once::Once;
use crate::pairing::{Now, Pairing};
use crate::push_watch::{self, Push};
use crate::routes;

/// How long the open requests have to end when a door closes.
pub(crate) const CLOSING: Duration = Duration::from_secs(2);

/// Cheap to clone.
#[derive(Clone)]
pub struct Gateway(pub(crate) Arc<Inner>);

pub(crate) struct Inner {
    /// `None` only while it is dropped.
    client: Option<Arc<dyn RemoteClient>>,
    pub devices: Devices,
    pub pairing: Pairing,
    pub once: Once,
    pub live: broadcast::Sender<Signal>,
    pub lately: live::Lately,
    pub push: Push,
    /// What the phones were answered last.
    pub given: Given,
    pub log: Box<dyn DeviceLog>,
    pub version: String,
    /// Closed once the client is gone.
    gone: Option<watch::Sender<()>>,
}

impl Inner {
    /// `None` never happens while someone holds the gateway.
    pub fn client(&self) -> Option<Arc<dyn RemoteClient>> {
        self.client.clone()
    }
}

impl Drop for Inner {
    /// The HTTP client holds a runtime, which cannot be dropped on a thread of another one.
    fn drop(&mut self) {
        if let Some(client) = self.client.take() {
            let gone = self.gone.take();
            std::thread::spawn(move || {
                drop(client);
                drop(gone);
            });
        }
    }
}

impl Gateway {
    /// `client` speaks to the local API. `version` is shown on the phones.
    pub fn new(
        client: Arc<dyn RemoteClient>,
        devices: Devices,
        log: Box<dyn DeviceLog>,
        version: &str,
    ) -> Self {
        Self::telling(client, devices, log, version, Push::default())
    }

    pub(crate) fn telling(
        client: Arc<dyn RemoteClient>,
        devices: Devices,
        log: Box<dyn DeviceLog>,
        version: &str,
        push: Push,
    ) -> Self {
        let inner = Arc::new(Inner {
            client: Some(client),
            devices,
            pairing: Pairing::default(),
            once: Once::default(),
            live: broadcast::channel(live::BUFFER).0,
            lately: live::Lately::default(),
            push,
            given: Given::default(),
            log,
            version: version.to_owned(),
            gone: Some(watch::channel(()).0),
        });
        live::follow(&inner);
        push_watch::follow(&inner);
        Self(inner)
    }

    /// Opens the pairing window of a channel; the one already open dies.
    pub fn open_pairing(
        &self,
        channel: MobileChannel,
        url: &str,
    ) -> Result<MobilePairing, secret::NoRandom> {
        self.0.pairing.open(channel, url.to_owned(), Now::read())
    }

    pub fn close_pairing(&self) {
        self.0.pairing.close();
    }

    /// Closes the window of a channel that no longer works.
    pub fn close_pairing_of(&self, channel: MobileChannel) {
        self.0.pairing.close_channel(channel);
    }

    pub fn pairing(&self) -> Option<MobilePairing> {
        self.0.pairing.shown(Now::read())
    }

    /// Latest paired first, with those that could not be forgotten yet.
    pub fn devices(&self) -> Vec<MobileDevice> {
        self.0.devices.all()
    }

    pub(crate) fn pair(
        &self,
        name: &str,
        channel: MobileChannel,
    ) -> Result<(MobileDevice, Credential), DevicesError> {
        let (device, given) = self.0.devices.add(name, channel, Timestamp::now())?;
        self.0.log.paired(&device);
        Ok((device, given))
    }

    /// Takes a phone out and closes its live connections at once, then forgets it. `false`: there
    /// is no such phone. An error means that the file was not written: the phone is out, and stays
    /// in the list until [`Self::settle`] succeeds. A restart before that would let it in again.
    pub fn revoke(&self, id: &str) -> io::Result<bool> {
        if !self.0.devices.deny(id) {
            return Ok(false);
        }
        let _ = self.0.live.send(Signal::Revoked(id.to_owned()));
        self.settle()?;
        Ok(true)
    }

    /// Forgets the revoked phones the file still names. Only then does the journal say it.
    pub fn settle(&self) -> io::Result<()> {
        for device in self.0.devices.settle()? {
            self.0.log.revoked(&device);
        }
        Ok(())
    }

    /// Lets the gateway go, once its doors are closed, and waits until nothing can speak to the
    /// service for it any more. `false`: a call was still at work after `limit`.
    pub async fn close(self, limit: Duration) -> bool {
        let mut gone = match &self.0.gone {
            Some(gone) => gone.subscribe(),
            None => return true,
        };
        drop(self);
        // Nothing is ever said there: it ends when the client is dropped.
        tokio::time::timeout(limit, gone.changed()).await.is_ok()
    }

    /// The routes behind one door. `closing`: true once the door closes.
    pub(crate) fn router(&self, door: Door, closing: watch::Receiver<bool>) -> axum::Router {
        routes::router(routes::Phone {
            gateway: self.clone(),
            door: Arc::new(door),
            closing,
        })
    }

    /// Answers the phones on `listener`, for `door` only.
    pub fn listen(&self, listener: TcpListener, door: Door) -> io::Result<Listening> {
        self.listen_with(listener, door, |router| router)
    }

    /// [`Self::listen`] with something in front of the routes: the demo.
    pub fn listen_with(
        &self,
        listener: TcpListener,
        door: Door,
        front: impl FnOnce(axum::Router) -> axum::Router,
    ) -> io::Result<Listening> {
        let address = listener.local_addr()?;
        let (stop, closing) = watch::channel(false);
        let app = front(self.router(door, closing.clone()));
        let task = tokio::spawn(connections::serve(
            listener,
            app,
            Limits::default(),
            closing,
        ));
        Ok(Listening {
            address,
            stop,
            task,
        })
    }
}

/// An open door. Dropped, it closes too.
pub struct Listening {
    address: SocketAddr,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl Listening {
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Frees the port, closes the live connections, and lets the open requests end.
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let mut task = self.task;
        if tokio::time::timeout(CLOSING, &mut task).await.is_err() {
            task.abort();
            let _ = task.await;
        }
    }
}

#[cfg(test)]
mod tests;
