//! The socket between the service and the door of the phones (`honeypot-mobile`).
//!
//! The service opens and closes the door, but the door is built on what the screens show: were the
//! service to use it directly, each change of a screen would compile the service again. So the
//! service only knows the traits below, and the program (`honeypot-cli`) plugs the door in.

mod door;

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use honeypot_core::mobile::{MobileChannel, MobileDevice, MobilePairing};
use tokio::net::TcpListener;

pub use door::Door;

/// Where the comings and goings of the phones are written: the global journal of the service.
pub trait DeviceLog: Send + Sync + 'static {
    fn paired(&self, device: &MobileDevice);
    fn revoked(&self, device: &MobileDevice);
}

/// What a gate is made with.
pub struct Opening {
    /// The local API the gate is a client of: `http://127.0.0.1:7420`, and the token it accepts.
    pub base_url: String,
    pub token: String,
    /// The file of the paired phones.
    pub phones: PathBuf,
    pub log: Box<dyn DeviceLog>,
    /// Shown on the phones.
    pub version: String,
}

/// Makes the gate. These methods read files or make a client: never on a thread of the runtime.
pub trait GateMaker: Send + Sync + 'static {
    /// This build holds the page of the phones.
    fn has_page(&self) -> bool;
    /// The paired phones of this file, latest first, while no gate holds it.
    fn devices(&self, phones: &Path) -> Vec<MobileDevice>;
    fn make(&self, opening: Opening) -> Arc<dyn PhoneGate>;
}

/// What every door shares: the phones and the pairing window.
#[async_trait]
pub trait PhoneGate: Send + Sync + 'static {
    /// Opens the pairing window of a channel; the one already open dies.
    fn open_pairing(&self, channel: MobileChannel, url: &str) -> io::Result<MobilePairing>;
    fn close_pairing(&self);
    /// Closes the window of a channel that no longer works.
    fn close_pairing_of(&self, channel: MobileChannel);
    fn pairing(&self) -> Option<MobilePairing>;
    /// Latest paired first, with those that could not be forgotten yet.
    fn devices(&self) -> Vec<MobileDevice>;
    /// Takes a phone out at once, then forgets it. `false`: there is no such phone. An error: the
    /// file was not written, and [`Self::settle`] tries again.
    fn revoke(&self, id: &str) -> io::Result<bool>;
    /// Forgets the revoked phones the file still names.
    fn settle(&self) -> io::Result<()>;
    /// Answers the phones on `listener`, for `door` only.
    fn listen(&self, listener: TcpListener, door: Door) -> io::Result<Box<dyn OpenDoor>>;
    /// Lets the gate go, once its doors are closed, and waits until nothing can speak to the
    /// service for it any more. `false`: a call was still at work after `limit`.
    async fn close(self: Arc<Self>, limit: Duration) -> bool;
}

/// A door that answers.
#[async_trait]
pub trait OpenDoor: Send + Sync + 'static {
    fn address(&self) -> SocketAddr;
    /// Frees the port, closes the live connections, and lets the open requests end.
    async fn stop(self: Box<Self>);
}
