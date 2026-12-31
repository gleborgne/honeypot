//! The gateway as the service sees it (`honeypot-gate`).

use std::io;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use honeypot_client::http::{HttpClient, ServiceAddress};
use honeypot_core::mobile::{MobileChannel, MobileDevice, MobilePairing};
use honeypot_gate::{Door, GateMaker, OpenDoor, Opening, PhoneGate};
use tokio::net::TcpListener;

use crate::devices::Devices;
use crate::gateway::{Gateway, Listening};
use crate::page;

/// Makes the real door, a client of the local API over HTTP.
#[derive(Debug, Clone, Copy, Default)]
pub struct PhoneGates;

impl GateMaker for PhoneGates {
    fn has_page(&self) -> bool {
        page::is_built()
    }

    fn devices(&self, phones: &Path) -> Vec<MobileDevice> {
        Devices::load(phones.to_owned()).all()
    }

    fn make(&self, opening: Opening) -> Arc<dyn PhoneGate> {
        let client = HttpClient::new(ServiceAddress {
            base_url: opening.base_url,
            token: Some(opening.token),
            token_file: None,
        });
        let devices = Devices::load(opening.phones);
        let gateway = Gateway::new(Arc::new(client), devices, opening.log, &opening.version);
        Arc::new(gateway)
    }
}

#[async_trait]
impl PhoneGate for Gateway {
    fn open_pairing(&self, channel: MobileChannel, url: &str) -> io::Result<MobilePairing> {
        self.open_pairing(channel, url).map_err(io::Error::other)
    }

    fn close_pairing(&self) {
        self.close_pairing();
    }

    fn close_pairing_of(&self, channel: MobileChannel) {
        self.close_pairing_of(channel);
    }

    fn pairing(&self) -> Option<MobilePairing> {
        self.pairing()
    }

    fn devices(&self) -> Vec<MobileDevice> {
        self.devices()
    }

    fn revoke(&self, id: &str) -> io::Result<bool> {
        self.revoke(id)
    }

    fn settle(&self) -> io::Result<()> {
        self.settle()
    }

    fn listen(&self, listener: TcpListener, door: Door) -> io::Result<Box<dyn OpenDoor>> {
        Ok(Box::new(self.listen(listener, door)?))
    }

    async fn close(self: Arc<Self>, limit: Duration) -> bool {
        let gateway = Gateway::clone(&self);
        // Its share of the gateway would be waited for until `limit`.
        drop(self);
        gateway.close(limit).await
    }
}

#[async_trait]
impl OpenDoor for Listening {
    fn address(&self) -> SocketAddr {
        self.address()
    }

    async fn stop(self: Box<Self>) {
        Listening::stop(*self).await;
    }
}
