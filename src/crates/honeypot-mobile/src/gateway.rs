//! The gateway: what every door shares (the phones, the pairing window, the live updates), and the
//! listeners.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use honeypot_client::RemoteClient;
use honeypot_core::mobile::{MobileChannel, MobileDevice, MobilePairing};
use jiff::Timestamp;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

use crate::devices::{Devices, DevicesError};
use crate::door::Door;
use crate::live::{self, Signal};
use crate::once::Once;
use crate::pairing::Pairing;
use crate::{routes, secret};

/// How long the open requests have to end when a door closes.
const CLOSING: Duration = Duration::from_secs(2);

/// Where the comings and goings of the phones are written: the global journal of the service.
pub trait DeviceLog: Send + Sync + 'static {
    fn paired(&self, device: &MobileDevice);
    fn revoked(&self, device: &MobileDevice);
}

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
    pub log: Box<dyn DeviceLog>,
    pub version: String,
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
            std::thread::spawn(move || drop(client));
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
        let inner = Arc::new(Inner {
            client: Some(client),
            devices,
            pairing: Pairing::default(),
            once: Once::default(),
            live: broadcast::channel(live::BUFFER).0,
            log,
            version: version.to_owned(),
        });
        live::follow(&inner);
        Self(inner)
    }

    /// Opens the pairing window of a channel; the one already open dies.
    pub fn open_pairing(
        &self,
        channel: MobileChannel,
        url: &str,
    ) -> Result<MobilePairing, secret::NoRandom> {
        self.0
            .pairing
            .open(channel, url.to_owned(), Timestamp::now())
    }

    pub fn close_pairing(&self) {
        self.0.pairing.close();
    }

    /// Closes the window of a channel that no longer works.
    pub fn close_pairing_of(&self, channel: MobileChannel) {
        self.0.pairing.close_channel(channel);
    }

    pub fn pairing(&self) -> Option<MobilePairing> {
        self.0.pairing.shown(Timestamp::now())
    }

    /// Latest paired first.
    pub fn devices(&self) -> Vec<MobileDevice> {
        self.0.devices.all()
    }

    pub(crate) fn pair(
        &self,
        name: &str,
        channel: MobileChannel,
    ) -> Result<(MobileDevice, String), DevicesError> {
        let (device, token) = self.0.devices.add(name, channel, Timestamp::now())?;
        self.0.log.paired(&device);
        Ok((device, token))
    }

    /// Forgets a phone and closes its live connections at once. `false`: there is no such phone.
    /// An error means that the file was not written: the phone is out, until a restart reads the
    /// old file again.
    pub fn revoke(&self, id: &str) -> io::Result<bool> {
        let Some(device) = self.devices().into_iter().find(|device| device.id == id) else {
            return Ok(false);
        };
        let removed = self.0.devices.remove(id);
        let _ = self.0.live.send(Signal::Revoked(id.to_owned()));
        self.0.log.revoked(&device);
        removed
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
        let task = tokio::spawn(async move {
            let mut closing = closing;
            let serving = axum::serve(listener, app).with_graceful_shutdown(async move {
                let _ = closing.wait_for(|closing| *closing).await;
            });
            if let Err(error) = serving.await {
                tracing::error!(%error, "a listener of the phones stopped");
            }
        });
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
        }
    }
}

#[cfg(test)]
mod tests;
