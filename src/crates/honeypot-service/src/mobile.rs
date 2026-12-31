//! The phones: opens and closes the doors of `honeypot-gate` as the settings say, and follows
//! what moves under them (the address on the network, Tailscale).
//!
//! The gateway is a client of the local API like any other: it never sees [`crate::AppState`].

mod entry;
pub mod network;
pub mod tailscale;

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard as StdMutexGuard};
use std::time::{Duration, Instant};

use honeypot_core::mobile::{
    MobileChannel, MobileChannelState, MobileDevice, MobilePairing, MobileProblem, MobileStatus,
};
use honeypot_core::{DeviceId, GlobalEvent};
use honeypot_gate::{DeviceLog, Door, GateMaker, OpenDoor, Opening, PhoneGate};
use honeypot_store::MachineSettings;
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};

use crate::core::Core;
use crate::error::{ApiError, ApiResult};
use entry::{Entry, Owned};
use network::Network;
use tailscale::{Tailscale, Trouble};

/// How long the calls of the phones have to end when the service stops.
const CLOSING: Duration = Duration::from_secs(5);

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
    /// What makes the doors: `honeypot_mobile::PhoneGates`. `None`: no phone can come in.
    pub gates: Option<Arc<dyn GateMaker>>,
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
            gates: None,
            has_page: false,
            follow: Duration::from_secs(10),
            follow_tailscale: Duration::from_secs(30),
        }
    }
}

impl MobileSetup {
    /// The usual ways in, with these doors.
    pub fn with_gates(gates: impl GateMaker) -> Self {
        Self {
            has_page: gates.has_page(),
            gates: Some(Arc::new(gates)),
            ..Self::default()
        }
    }
}

/// One way in.
#[derive(Default)]
struct Way {
    /// The door that is open, and the address it is for.
    open: Option<(Box<dyn OpenDoor>, String)>,
    /// When Tailscale was last asked.
    asked: Option<Instant>,
    stopped: bool,
}

impl Way {
    async fn close(&mut self) {
        if let Some((listening, _)) = self.open.take() {
            listening.stop().await;
        }
    }
}

/// Where the ways in stand, for whoever asks.
#[derive(Default)]
struct Shown {
    tailscale: MobileChannelState,
    lan: MobileChannelState,
}

impl Shown {
    fn of(&mut self, channel: MobileChannel) -> &mut MobileChannelState {
        match channel {
            MobileChannel::Tailscale => &mut self.tailscale,
            MobileChannel::Lan => &mut self.lan,
        }
    }
}

#[derive(Default)]
struct Made {
    /// Made at the first need: it holds connections to the local API.
    gateway: Option<Arc<dyn PhoneGate>>,
    stopped: bool,
}

/// Revoking a phone or closing its pairing window must never wait for a command of Tailscale, nor
/// for a door that closes: `made` is held for the time of a file, `shown` for no time at all.
pub struct Phones {
    core: Arc<Core>,
    setup: MobileSetup,
    /// The local API, as the gateway reaches it.
    base_url: String,
    token: String,
    owned: Owned,
    made: Mutex<Made>,
    shown: StdMutex<Shown>,
    lan: Mutex<Way>,
    tailscale: Mutex<Way>,
    /// Moves each time the settings change: whoever waits for Tailscale starts again.
    changes: watch::Sender<u64>,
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

/// In the global folder: the paired phones, and what HoneyPot added to Tailscale.
pub(crate) const PHONES_FILE: &str = "phones.json";
pub(crate) const ENTRY_FILE: &str = "tailscale-entry.json";

impl Phones {
    /// `api`: where the local API listens, and `token` what it accepts from the gateway. Nothing
    /// opens before [`Self::follow`].
    pub fn new(core: Arc<Core>, setup: MobileSetup, api: SocketAddr, token: &str) -> Arc<Self> {
        let owned = core.layout.global_dir().join(ENTRY_FILE);
        Arc::new(Self {
            core,
            setup,
            base_url: format!("http://{api}"),
            token: token.to_owned(),
            owned: Owned::at(owned),
            made: Mutex::default(),
            shown: StdMutex::default(),
            lan: Mutex::default(),
            tailscale: Mutex::default(),
            changes: watch::channel(0).0,
        })
    }

    /// Opens what the settings ask for, then keeps it open until the service stops.
    pub async fn follow(self: Arc<Self>) {
        let mut stop = self.core.subscribe_shutdown();
        let lan = async {
            loop {
                self.refresh_lan().await;
                self.settle().await;
                tokio::time::sleep(self.setup.follow).await;
            }
        };
        let tailscale = async {
            loop {
                self.look_at_tailscale(false).await;
                tokio::time::sleep(self.setup.follow).await;
            }
        };
        // Stopping does not wait for Tailscale: its command is killed with the round.
        tokio::select! {
            _ = stop.wait_for(|stopped| *stopped) => {}
            () = lan => {}
            () = tailscale => {}
        }
    }

    /// Closes the doors for good, and waits until nothing can speak to the API for the phones. The
    /// entry of Tailscale stays: it leads nowhere until the service is back.
    pub async fn stop(&self) {
        let close = async |way: &Mutex<Way>| {
            let mut way = way.lock().await;
            way.stopped = true;
            way.close().await;
        };
        tokio::join!(close(&self.tailscale), close(&self.lan));
        let gateway = {
            let mut made = self.made.lock().await;
            made.stopped = true;
            made.gateway.take()
        };
        if let Some(gateway) = gateway
            && !gateway.close(CLOSING).await
        {
            tracing::warn!("a call of a phone was still at work when the service stopped");
        }
    }

    /// Applies the settings now, and says where the channels stand. What Tailscale was asked for
    /// the former settings is given up.
    pub async fn apply(&self) -> ApiResult<MobileStatus> {
        self.changes.send_modify(|n| *n += 1);
        let mut stop = self.core.subscribe_shutdown();
        let applied = async {
            tokio::join!(self.refresh_lan(), self.look_at_tailscale(true));
            self.status().await
        };
        tokio::select! {
            _ = stop.wait_for(|stopped| *stopped) => Err(stopping()),
            status = applied => status,
        }
    }

    pub async fn status(&self) -> ApiResult<MobileStatus> {
        let (pairing, devices) = {
            let made = self.made.lock().await;
            match &made.gateway {
                Some(gateway) => (gateway.pairing(), gateway.devices()),
                // Nobody else holds the file while `made` is locked.
                None => {
                    let devices = match self.setup.gates.clone() {
                        Some(gates) => {
                            let path = self.devices_file();
                            blocking(move || gates.devices(&path)).await?
                        }
                        None => Vec::new(),
                    };
                    (None, devices)
                }
            }
        };
        let shown = self.shown();
        Ok(MobileStatus {
            tailscale: shown.tailscale.clone(),
            lan: shown.lan.clone(),
            pairing,
            devices,
        })
    }

    /// Opens a pairing window on a channel that works.
    pub async fn open_pairing(&self, channel: MobileChannel) -> ApiResult<MobilePairing> {
        let off = || ApiError::conflict("mobile_channel_off", "this way in is not open");
        let url = || self.shown().of(channel).url.clone();
        let gateway = self.made.lock().await.gateway.clone();
        let (Some(gateway), Some(address)) = (gateway, url()) else {
            return Err(off());
        };
        let pairing = (gateway.open_pairing(channel, &address)).map_err(ApiError::internal)?;
        // A way that closes says so, then closes its window: one of us sees the other.
        if url().as_ref() != Some(&address) {
            gateway.close_pairing_of(channel);
            return Err(off());
        }
        Ok(pairing)
    }

    pub async fn close_pairing(&self) {
        if let Some(gateway) = &self.made.lock().await.gateway {
            gateway.close_pairing();
        }
    }

    pub async fn revoke(&self, id: &str) -> ApiResult<()> {
        let (gateway, wanted) = (self.gateway().await?, id.to_owned());
        match blocking(move || gateway.revoke(&wanted)).await? {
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

    /// Forgets the revoked phones that could not be forgotten at once.
    async fn settle(&self) {
        let Some(gateway) = self.made.lock().await.gateway.clone() else {
            return;
        };
        if let Ok(Err(error)) = blocking(move || gateway.settle()).await {
            tracing::warn!(%error, "a revoked phone is still in the list on the disk");
        }
    }

    fn devices_file(&self) -> std::path::PathBuf {
        self.core.layout.global_dir().join(PHONES_FILE)
    }

    async fn gateway(&self) -> ApiResult<Arc<dyn PhoneGate>> {
        let mut made = self.made.lock().await;
        if made.stopped {
            return Err(stopping());
        }
        if let Some(gateway) = &made.gateway {
            return Ok(gateway.clone());
        }
        let Some(gates) = self.setup.gates.clone() else {
            return Err(ApiError::internal(io::Error::other(
                "this program has no door for the phones",
            )));
        };
        let opening = Opening {
            base_url: self.base_url.clone(),
            token: self.token.clone(),
            phones: self.devices_file(),
            log: Box::new(Journal(Arc::clone(&self.core))),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        };
        // The gate may hold a runtime of its own: it is not made on a thread of this one.
        let gateway = blocking(move || gates.make(opening)).await?;
        Ok(made.gateway.insert(gateway).clone())
    }

    fn shown(&self) -> StdMutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn works(&self, channel: MobileChannel, url: String) {
        *self.shown().of(channel) = MobileChannelState {
            on: true,
            url: Some(url),
            ..MobileChannelState::default()
        };
    }

    fn failed(&self, channel: MobileChannel, on: bool, trouble: Trouble) {
        *self.shown().of(channel) = MobileChannelState {
            on,
            url: None,
            problem: Some(trouble.problem),
            detail: trouble.detail,
        };
    }

    /// Nobody pairs nor comes in any more by this way, which is locked by the caller.
    async fn close(&self, channel: MobileChannel, way: &mut Way) {
        self.shown().of(channel).url = None;
        if let Some(gateway) = &self.made.lock().await.gateway {
            gateway.close_pairing_of(channel);
        }
        way.close().await;
    }

    /// Read once the way is locked: what was wanted before may no longer be.
    fn is_wanted(&self, channel: MobileChannel) -> bool {
        let mobile = match MachineSettings::load(&self.core.layout) {
            Ok(settings) => settings.mobile,
            Err(error) => {
                tracing::warn!(%error, "the settings of the phones cannot be read: nothing changes");
                return self.shown().of(channel).on;
            }
        };
        match channel {
            MobileChannel::Tailscale => mobile.tailscale,
            MobileChannel::Lan => mobile.lan,
        }
    }

    async fn refresh_lan(&self) {
        const LAN: MobileChannel = MobileChannel::Lan;
        let mut lan = self.lan.lock().await;
        if lan.stopped {
            return;
        }
        let on = self.is_wanted(LAN);
        self.shown().lan.on = on;
        let address = if on { self.lan_address().await } else { None };
        let same = (lan.open.as_ref().zip(address))
            .is_some_and(|((open, _), address)| open.address().ip() == address);
        if same {
            return;
        }
        if lan.open.is_some() {
            // The phones paired on the old address stay paired; the code was for that address.
            self.close(LAN, &mut lan).await;
        }
        if !on {
            self.shown().lan = MobileChannelState::default();
            return;
        }
        let opened = async {
            if !self.setup.has_page {
                return Err(Trouble::new(MobileProblem::PageMissing, None));
            }
            let address = address.ok_or_else(|| Trouble::new(MobileProblem::NoNetwork, None))?;
            self.open(address, self.setup.lan_port, Door::lan).await
        };
        match opened.await {
            Ok((listening, url)) => {
                lan.open = Some((listening, url.clone()));
                self.works(LAN, url);
            }
            Err(trouble) => self.failed(LAN, on, trouble),
        }
    }

    async fn lan_address(&self) -> Option<Ipv4Addr> {
        let network = Arc::clone(&self.setup.network);
        blocking(move || network.address()).await.ok().flatten()
    }

    /// [`Self::refresh_tailscale`], given up as soon as the settings change: the new ones do not
    /// wait for the answer to the old ones. `now`: someone waits, so Tailscale is asked at once.
    async fn look_at_tailscale(&self, now: bool) {
        loop {
            let mut changes = self.changes.subscribe();
            tokio::select! {
                () = self.refresh_tailscale(now) => return,
                _ = changes.changed() => if !now {
                    return;
                }
            }
        }
    }

    async fn refresh_tailscale(&self, now: bool) {
        const TAILSCALE: MobileChannel = MobileChannel::Tailscale;
        let mut way = self.tailscale.lock().await;
        if way.stopped {
            return;
        }
        let on = self.is_wanted(TAILSCALE);
        let recent = (way.asked).is_some_and(|at| at.elapsed() < self.setup.follow_tailscale);
        if !on {
            // The door first: whatever Tailscale says, nobody comes in any more.
            self.shown().tailscale.on = false;
            if way.open.is_some() {
                self.close(TAILSCALE, &mut way).await;
            }
            if self.owned.is_empty() {
                self.shown().tailscale = MobileChannelState::default();
                return;
            }
        }
        if recent && !now {
            return;
        }
        way.asked = Some(Instant::now());
        if on {
            self.shown().tailscale.on = true;
            match self.open_tailscale(&mut way).await {
                Ok(url) => self.works(TAILSCALE, url),
                Err(trouble) => {
                    self.close(TAILSCALE, &mut way).await;
                    self.failed(TAILSCALE, on, trouble);
                }
            }
            return;
        }
        match self.owned.turn_off(&*self.setup.tailscale).await {
            // Without Tailscale the entry leads nowhere; it is looked for again if it comes back.
            Err(trouble) if trouble.problem == MobileProblem::TailscaleFailed => {
                self.failed(TAILSCALE, on, trouble);
            }
            _ => self.shown().tailscale = MobileChannelState::default(),
        }
    }

    async fn open_tailscale(&self, way: &mut Way) -> Result<String, Trouble> {
        if !self.setup.has_page {
            return Err(Trouble::new(MobileProblem::PageMissing, None));
        }
        let tailscale = &*self.setup.tailscale;
        let name = tailscale::name(tailscale).await?;
        let https = self.setup.tailscale_https;
        let authority = match https {
            443 => name.clone(),
            port => format!("{name}:{port}"),
        };
        let door = Door::tailscale(&authority);
        let url = door.url().to_owned();
        if (way.open.as_ref()).is_some_and(|(_, open)| *open != url) {
            self.close(MobileChannel::Tailscale, way).await;
        }
        // Listening first: Tailscale never leads to a port another program could hold.
        let port = match &way.open {
            Some((listening, _)) => listening.address().port(),
            None => {
                let port = self.setup.tailscale_port;
                let opened = self.open(Ipv4Addr::LOCALHOST, port, |_| door).await?;
                way.open.insert(opened).0.address().port()
            }
        };
        let entry = Entry { name, https, port };
        self.owned.turn_on(&entry, tailscale).await?;
        Ok(url)
    }

    /// Listens on one address, never on all of them.
    async fn open(
        &self,
        address: Ipv4Addr,
        port: u16,
        door: impl FnOnce(SocketAddr) -> Door,
    ) -> Result<(Box<dyn OpenDoor>, String), Trouble> {
        let trouble = |error: io::Error| {
            let problem = match error.kind() {
                io::ErrorKind::AddrNotAvailable => MobileProblem::NoNetwork,
                _ => MobileProblem::PortTaken,
            };
            Trouble::new(problem, error.to_string())
        };
        let gateway = self.gateway().await.map_err(|error| {
            tracing::error!(?error, "the phones cannot come in");
            Trouble::new(MobileProblem::Unknown, None)
        })?;
        let listener = TcpListener::bind((address, port)).await.map_err(trouble)?;
        let door = door(listener.local_addr().map_err(trouble)?);
        let url = door.url().to_owned();
        let listening = gateway.listen(listener, door).map_err(trouble)?;
        tracing::info!(%url, "the phones can come in");
        Ok((listening, url))
    }
}

fn stopping() -> ApiError {
    ApiError::internal(io::Error::other("the service is stopping"))
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> ApiResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(ApiError::internal)
}
