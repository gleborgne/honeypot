//! The service of this computer stops answering: the screens stay, on what is known, and the app
//! tries again by itself. The start-up screens are for a service that never answered, or that
//! refuses the app.

use std::time::Instant;

use super::Shell;
use crate::service_process::{Failure, ServiceState};
use honeypot_view::outage::Outage;

/// It may answer again without anyone doing anything.
fn may_pass(state: &ServiceState) -> bool {
    match state {
        ServiceState::Running { .. } => true,
        ServiceState::Connecting | ServiceState::NeedsRoot => false,
        ServiceState::Failed(failure) => match failure {
            Failure::Spawn(_)
            | Failure::Exited(_)
            | Failure::Timeout
            | Failure::Lost
            | Failure::Unreachable(_) => true,
            Failure::NoBinary
            | Failure::KeyRefused
            | Failure::ServiceTooOld(_)
            | Failure::AppTooOld(_)
            | Failure::StopRefused
            | Failure::TokenRefused => false,
        },
    }
}

impl Shell {
    /// The app has something to show: the service runs, or it did and only fell silent.
    pub fn shows_screens(&self) -> bool {
        let state = self.service.state();
        matches!(state, ServiceState::Running { .. })
            || self.store.outage.is_some()
            || self.store.knows_tasks() && may_pass(&state)
    }

    /// Follows the silence, and tries again when it is time. Returns whether to draw again.
    pub(super) fn follow_outage(&mut self) -> bool {
        let state = self.service.state();
        let running = matches!(state, ServiceState::Running { .. });
        if running && self.store.connection.is_none() {
            self.store.heard();
            return self.store.outage.take().is_some();
        }
        // A try under way says nothing yet: neither a silence that begins, nor one that ends.
        let trying = state == ServiceState::Connecting;
        if !trying && !may_pass(&state) {
            return self.store.outage.take().is_some();
        }
        let now = Instant::now();
        if self.store.outage.is_none() {
            if trying || !self.store.knows_tasks() {
                return false;
            }
            self.store.outage = Some(Outage::new(self.store.last_heard(), now));
        }
        let due = (self.store.outage.as_mut()).is_some_and(|outage| outage.is_due(now));
        if due {
            self.service.start();
        }
        // The seconds before the next try.
        due || self.tick.is_multiple_of(4)
    }

    /// "Try again", without waiting.
    pub fn retry_service(&mut self) {
        if let Some(outage) = &mut self.store.outage {
            outage.try_now(Instant::now());
        }
        self.service.start();
    }
}
