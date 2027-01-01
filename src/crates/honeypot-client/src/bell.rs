//! Wakes who waits for the events of the services. The events themselves go through the channels
//! of [`crate::ServiceClient::subscribe`]: a window would have to look at them again and again to
//! know that one arrived.

use std::sync::OnceLock;

use tokio::sync::watch;

fn bell() -> &'static watch::Sender<()> {
    static BELL: OnceLock<watch::Sender<()>> = OnceLock::new();
    BELL.get_or_init(|| watch::channel(()).0)
}

/// An event was put in the channels.
pub(crate) fn ring() {
    bell().send_replace(());
}

/// One who waits. What rang since the last wait is not lost, and several rings are one.
pub struct Listener(watch::Receiver<()>);

pub fn listen() -> Listener {
    Listener(bell().subscribe())
}

impl Listener {
    /// On any executor: it needs no tokio runtime.
    pub async fn rung(&mut self) {
        // The bell lives as long as the program.
        let _ = self.0.changed().await;
    }
}
