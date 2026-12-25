//! The other machines the person added, and the link to each of them. They last as long as the
//! process: the window may close and open again, the notifications go on.
//!
//! Each machine runs its own service and owns its tasks. The app reaches it through a tunnel the
//! person opens; `store.rs` puts the tasks of all the machines together.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use honeypot_client::ServiceClient;
use honeypot_client::link::{MachineLink, Pace};
use honeypot_core::MachineId;
use honeypot_view::machines::Profile;

use crate::{notify, prefs, quiet};

pub mod demo;
pub mod keys;

pub struct Machine {
    pub profile: Profile,
    pub link: Arc<MachineLink>,
}

static MACHINES: Mutex<Vec<Arc<Machine>>> = Mutex::new(Vec::new());

fn list() -> MutexGuard<'static, Vec<Arc<Machine>>> {
    MACHINES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The machines, in the order they were added.
pub fn all() -> Vec<Arc<Machine>> {
    list().clone()
}

/// Links the machines this computer remembers. `here`: the service of this computer, which knows
/// what the person wants to be told.
pub fn start(here: &Arc<dyn ServiceClient>) {
    for profile in prefs::machines() {
        // Without its key the machine refuses the app, and its page says what to do.
        let key = keys::read(&profile.id).unwrap_or_default();
        link(profile, key, here);
    }
}

fn link(profile: Profile, key: String, here: &Arc<dyn ServiceClient>) {
    let link = MachineLink::follow(profile.id.clone(), &profile.url, key, Pace::default());
    if !quiet::is_on() {
        notify::spawn(&link.client, here, notify::OsNotifier);
    }
    let link = Arc::new(link);
    list().push(Arc::new(Machine { profile, link }));
}

/// The machines of the demo.
pub fn set_fixed(machines: Vec<(Profile, MachineLink)>) {
    let machines = machines.into_iter().map(|(profile, link)| {
        let link = Arc::new(link);
        Arc::new(Machine { profile, link })
    });
    *list() = machines.collect();
}

/// Adds a machine. Its key is kept first: without it nothing is added.
pub fn add(profile: Profile, key: String, here: &Arc<dyn ServiceClient>) -> io::Result<()> {
    keys::keep(&profile.id, &key)?;
    link(profile, key, here);
    remember();
    Ok(())
}

pub fn rename(id: &MachineId, name: &str) {
    for machine in list().iter_mut().filter(|m| m.profile.id == *id) {
        let profile = Profile {
            name: name.to_owned(),
            ..machine.profile.clone()
        };
        let link = Arc::clone(&machine.link);
        *machine = Arc::new(Machine { profile, link });
    }
    remember();
}

/// The machine leaves this app. Nothing changes there.
pub fn remove(id: &MachineId) {
    list().retain(|m| m.profile.id != *id);
    remember();
    if let Err(error) = keys::forget(id) {
        eprintln!("honeypot-desktop: cannot forget the key of a machine: {error}");
    }
}

fn remember() {
    let profiles = list().iter().map(|m| m.profile.clone()).collect();
    prefs::set_machines(profiles);
}
