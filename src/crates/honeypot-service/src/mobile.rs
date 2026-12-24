//! The phones: opens and closes the doors of `honeypot-mobile` as the settings say, and follows
//! what moves under them (the address on the network, Tailscale).
//!
//! The gateway is a client of the local API like any other: it never sees [`crate::AppState`].

pub mod network;
pub mod tailscale;

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_core::mobile::{
    MobileChannel, MobileChannelState, MobileDevice, MobilePairing, MobileProblem, MobileStatus,
};
use honeypot_core::{DeviceId, GlobalEvent};
use honeypot_mobile::devices::Devices;
use honeypot_mobile::door::Door;
use honeypot_mobile::gateway::{DeviceLog, Gateway, Listening};
use honeypot_store::{MachineSettings, MobileSettings};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, MutexGuard};

use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use network::Network;
use tailscale::{Entry, Tailscale, Trouble};

/// Where the phones come in, and what is outside HoneyPot (replaced in tests).
#[derive(Clone)]
pub struct MobileSetup {
    /// Port of this PC `tailscale serve` leads to.
    pub tailscale_port: u16,
    /// HTTPS port on Tailscale.
    pub tailscale_https: u16,
    pub lan_port: u16,
    pub network: Arc<dyn Network>,
    pub tailscale: Arc<dyn Tailscale>,
    /// This build holds the page of the phones.
    pub has_page: bool,
    /// How often the network is looked at while a door should be open.
    pub follow: Duration,
    /// The same for Tailscale, which costs two commands.
    pub follow_tailscale: Duration,
}

impl Default for MobileSetup {
    fn default() -> Self {
        Self {
            tailscale_port: 7421,
            tailscale_https: 7443,
            lan_port: 7422,
            network: Arc::new(network::Cards),
            tailscale: Arc::new(tailscale::Installed),
            has_page: honeypot_mobile::page::is_built(),
            follow: Duration::from_secs(10),
            follow_tailscale: Duration::from_secs(30),
        }
    }
}

/// One way in.
#[derive(Default)]
struct Channel {
    state: MobileChannelState,
    /// The door that is open, and the address it is for.
    open: Option<(Listening, String)>,
}

impl Channel {
    fn failed(&mut self, trouble: Trouble) {
        self.state.url = None;
        self.state.problem = Some(trouble.problem);
        self.state.detail = trouble.detail;
    }

    fn works(&mut self, url: String) {
        self.state.url = Some(url);
        self.state.problem = None;
        self.state.detail = None;
    }

    async fn close(&mut self) {
        self.state.url = None;
        if let Some((listening, _)) = self.open.take() {
            listening.stop().await;
        }
    }
}

#[derive(Default)]
struct Doors {
    /// Made at the first need: it holds connections to the local API.
    gateway: Option<Gateway>,
    tailscale: Channel,
    lan: Channel,
    /// When Tailscale was last asked.
    asked: Option<Instant>,
    stopped: bool,
}

pub struct Phones {
    core: Arc<Core>,
    setup: MobileSetup,
    /// The local API, as the gateway reaches it.
    api: ServiceAddress,
    doors: Mutex<Doors>,
}

/// Writes the comings and goings of the phones in the global journal.
struct Journal(Arc<Core>);

impl Journal {
    fn write(&self, event: GlobalEvent) {
        if let Err(error) = self.0.append_global(event) {
            tracing::error!(%error, "a phone was paired or removed, and the journal does not say it");
        }
    }
}

impl DeviceLog for Journal {
    fn paired(&self, device: &MobileDevice) {
        self.write(GlobalEvent::DevicePaired {
            device: DeviceId::from(device.id.clone()),
            name: device.name.clone(),
        });
    }

    fn revoked(&self, device: &MobileDevice) {
        self.write(GlobalEvent::DeviceRevoked {
            device: DeviceId::from(device.id.clone()),
        });
    }
}

impl Phones {
    /// `api`: where the local API listens. Nothing opens before [`Self::follow`].
    pub fn new(core: Arc<Core>, setup: MobileSetup, api: SocketAddr, token: &str) -> Arc<Self> {
        Arc::new(Self {
            core,
            setup,
            api: ServiceAddress {
                base_url: format!("http://{api}"),
                token: Some(token.to_owned()),
                token_file: None,
            },
            doors: Mutex::default(),
        })
    }

    /// Opens what the settings ask for, then keeps it open until the service stops.
    pub async fn follow(self: Arc<Self>) {
        let mut stop = self.core.subscribe_shutdown();
        loop {
            let round = async {
                drop(self.refresh(false).await);
                tokio::time::sleep(self.setup.follow).await;
            };
            // Stopping does not wait for Tailscale: its command is killed with the round.
            tokio::select! {
                _ = stop.wait_for(|stopped| *stopped) => break,
                () = round => {}
            }
        }
    }

    /// Closes the doors for good. The entry of Tailscale stays: it leads nowhere until the
    /// service is back.
    pub async fn stop(&self) {
        let mut doors = self.doors.lock().await;
        doors.stopped = true;
        let Doors { tailscale, lan, .. } = &mut *doors;
        tokio::join!(tailscale.close(), lan.close());
        doors.gateway = None;
    }

    /// Applies the settings now, and says where the channels stand.
    pub async fn apply(&self) -> ApiResult<MobileStatus> {
        let mut stop = self.core.subscribe_shutdown();
        let stopping = async {
            let _ = stop.wait_for(|stopped| *stopped).await;
        };
        tokio::select! {
            () = stopping => Err(ApiError::internal(io::Error::other(
                "the service is stopping",
            ))),
            doors = self.refresh(true) => self.status_of(&doors).await,
        }
    }

    pub async fn status(&self) -> ApiResult<MobileStatus> {
        let doors = self.doors.lock().await;
        self.status_of(&doors).await
    }

    async fn status_of(&self, doors: &Doors) -> ApiResult<MobileStatus> {
        Ok(MobileStatus {
            tailscale: doors.tailscale.state.clone(),
            lan: doors.lan.state.clone(),
            pairing: doors.gateway.as_ref().and_then(Gateway::pairing),
            devices: match &doors.gateway {
                Some(gateway) => gateway.devices(),
                None => self.with_devices(|devices| devices.all()).await?,
            },
        })
    }

    /// Opens a pairing window on a channel that works.
    pub async fn open_pairing(&self, channel: MobileChannel) -> ApiResult<MobilePairing> {
        let doors = self.doors.lock().await;
        let state = match channel {
            MobileChannel::Tailscale => &doors.tailscale.state,
            MobileChannel::Lan => &doors.lan.state,
        };
        let (Some(gateway), Some(url)) = (&doors.gateway, &state.url) else {
            return Err(ApiError::conflict(
                "mobile_channel_off",
                "this way in is not open",
            ));
        };
        gateway
            .open_pairing(channel, url)
            .map_err(ApiError::internal)
    }

    pub async fn close_pairing(&self) {
        if let Some(gateway) = &self.doors.lock().await.gateway {
            gateway.close_pairing();
        }
    }

    pub async fn revoke(&self, id: &str) -> ApiResult<()> {
        let doors = self.doors.lock().await;
        let removed = match doors.gateway.clone() {
            Some(gateway) => {
                let id = id.to_owned();
                blocking(move || gateway.revoke(&id)).await?
            }
            None => {
                let (wanted, core) = (id.to_owned(), Arc::clone(&self.core));
                self.with_devices(move |devices| {
                    let known = devices.all().into_iter().find(|d| d.id == wanted);
                    let removed = devices.remove(&wanted);
                    if let (Some(device), Ok(true)) = (&known, &removed) {
                        Journal(core).revoked(device);
                    }
                    removed
                })
                .await?
            }
        };
        match removed {
            Ok(true) => Ok(()),
            Ok(false) => Err(ApiError::not_found(
                "unknown_device",
                format!("no phone {id}"),
            )),
            Err(error) => Err(ApiError::internal(format!(
                "the list of phones cannot be written: {error}"
            ))),
        }
    }

    /// Reads the file of the phones while no gateway holds it (the doors are locked).
    async fn with_devices<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Devices) -> T + Send + 'static,
    ) -> ApiResult<T> {
        let path = self.devices_file();
        blocking(move || work(&Devices::load(path))).await
    }

    fn devices_file(&self) -> std::path::PathBuf {
        self.core.layout.global_dir().join("phones.json")
    }

    /// `now`: someone waits for the answer, so Tailscale is asked again too.
    async fn refresh(&self, now: bool) -> MutexGuard<'_, Doors> {
        let mut doors = self.doors.lock().await;
        if doors.stopped {
            return doors;
        }
        let wanted = match MachineSettings::load(&self.core.layout) {
            Ok(settings) => settings.mobile,
            Err(error) => {
                tracing::warn!(%error, "the settings of the phones cannot be read: nothing changes");
                MobileSettings {
                    tailscale: doors.tailscale.state.on,
                    lan: doors.lan.state.on,
                }
            }
        };
        if (wanted.tailscale || wanted.lan)
            && doors.gateway.is_none()
            && let Err(error) = self.make_gateway(&mut doors).await
        {
            tracing::error!(%error, "the phones cannot come in");
            return doors;
        }
        self.refresh_lan(&mut doors, wanted.lan).await;
        self.refresh_tailscale(&mut doors, wanted.tailscale, now)
            .await;
        doors
    }

    async fn make_gateway(&self, doors: &mut Doors) -> ApiResult<()> {
        let (api, path) = (self.api.clone(), self.devices_file());
        // The client holds a runtime of its own: it is not made on a thread of this one.
        let (client, devices) =
            blocking(move || (Arc::new(HttpClient::new(api)), Devices::load(path))).await?;
        doors.gateway = Some(Gateway::new(
            client,
            devices,
            Box::new(Journal(Arc::clone(&self.core))),
            env!("CARGO_PKG_VERSION"),
        ));
        Ok(())
    }

    async fn refresh_lan(&self, doors: &mut Doors, on: bool) {
        let Doors { gateway, lan, .. } = doors;
        lan.state.on = on;
        let Some(gateway) = gateway else { return };
        let address = if on { self.lan_address().await } else { None };
        let same = (lan.open.as_ref().zip(address))
            .is_some_and(|((open, _), address)| open.address().ip() == address);
        if same {
            return;
        }
        if lan.open.is_some() {
            // The phones paired on the old address stay paired; the code was for that address.
            gateway.close_pairing_of(MobileChannel::Lan);
            lan.close().await;
        }
        if !on {
            lan.state = MobileChannelState::default();
            return;
        }
        if !self.setup.has_page {
            lan.failed(Trouble::new(MobileProblem::PageMissing, None));
            return;
        }
        let Some(address) = address else {
            lan.failed(Trouble::new(MobileProblem::NoNetwork, None));
            return;
        };
        match open(gateway, address, self.setup.lan_port, Door::lan).await {
            Ok((listening, url)) => {
                lan.open = Some((listening, url.clone()));
                lan.works(url);
            }
            Err(trouble) => lan.failed(trouble),
        }
    }

    async fn lan_address(&self) -> Option<Ipv4Addr> {
        let network = Arc::clone(&self.setup.network);
        blocking(move || network.address()).await.ok().flatten()
    }

    async fn refresh_tailscale(&self, doors: &mut Doors, on: bool, now: bool) {
        let was_on = std::mem::replace(&mut doors.tailscale.state.on, on);
        let tailscale = &*self.setup.tailscale;
        if !on {
            let Some(gateway) = &doors.gateway else {
                return;
            };
            if !was_on {
                return;
            }
            gateway.close_pairing_of(MobileChannel::Tailscale);
            let port = (doors.tailscale.open.as_ref())
                .map_or(self.setup.tailscale_port, |(open, _)| open.address().port());
            // The door first: whatever Tailscale says, nobody comes in any more.
            doors.tailscale.close().await;
            doors.tailscale.state = MobileChannelState::default();
            doors.asked = None;
            let removed = self.entry(port).turn_off(tailscale).await;
            if let Err(trouble) = removed
                && trouble.problem == MobileProblem::TailscaleFailed
            {
                doors.tailscale.failed(trouble);
            }
            return;
        }
        let recent = (doors.asked).is_some_and(|at| at.elapsed() < self.setup.follow_tailscale);
        if recent && !now {
            return;
        }
        doors.asked = Some(Instant::now());
        if let Err(trouble) = self.open_tailscale(doors).await {
            if let Some(gateway) = &doors.gateway {
                gateway.close_pairing_of(MobileChannel::Tailscale);
            }
            doors.tailscale.close().await;
            doors.tailscale.failed(trouble);
        }
    }

    async fn open_tailscale(&self, doors: &mut Doors) -> Result<(), Trouble> {
        if !self.setup.has_page {
            return Err(Trouble::new(MobileProblem::PageMissing, None));
        }
        let Doors {
            gateway: Some(gateway),
            tailscale: channel,
            ..
        } = doors
        else {
            return Ok(());
        };
        let tailscale = &*self.setup.tailscale;
        let name = tailscale::name(tailscale).await?;
        let authority = match self.setup.tailscale_https {
            443 => name,
            port => format!("{name}:{port}"),
        };
        let door = Door::tailscale(&authority);
        let renamed = (channel.open.as_ref()).is_some_and(|(_, url)| url != door.url());
        if renamed {
            gateway.close_pairing_of(MobileChannel::Tailscale);
            channel.close().await;
        }
        let url = door.url().to_owned();
        // Listening first: Tailscale never leads to a port another program could hold.
        let port = match &channel.open {
            Some((listening, _)) => listening.address().port(),
            None => {
                let port = self.setup.tailscale_port;
                let (listening, url) = open(gateway, Ipv4Addr::LOCALHOST, port, |_| door).await?;
                let port = listening.address().port();
                channel.open = Some((listening, url));
                port
            }
        };
        self.entry(port).turn_on(tailscale).await?;
        channel.works(url);
        Ok(())
    }

    fn entry(&self, port: u16) -> Entry {
        Entry {
            https: self.setup.tailscale_https,
            port,
        }
    }
}

/// Listens on one address, never on all of them.
async fn open(
    gateway: &Gateway,
    address: Ipv4Addr,
    port: u16,
    door: impl FnOnce(SocketAddr) -> Door,
) -> Result<(Listening, String), Trouble> {
    let trouble = |error: io::Error| {
        let problem = match error.kind() {
            io::ErrorKind::AddrNotAvailable => MobileProblem::NoNetwork,
            _ => MobileProblem::PortTaken,
        };
        Trouble::new(problem, error.to_string())
    };
    let listener = TcpListener::bind((address, port)).await.map_err(trouble)?;
    let door = door(listener.local_addr().map_err(trouble)?);
    let url = door.url().to_owned();
    let listening = gateway.listen(listener, door).map_err(trouble)?;
    tracing::info!(%url, "the phones can come in");
    Ok((listening, url))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)
}
