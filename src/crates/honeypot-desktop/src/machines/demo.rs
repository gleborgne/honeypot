//! The other machines of the demo (`--mock`), for the screens that show several of them. The
//! other screens stay those of a person with one computer.

use std::sync::Arc;
use std::time::{Duration, Instant};

use honeypot_client::link::{LinkState, LinkView, MachineLink};
use honeypot_client::machine::{MachineInfo, Trouble};
use honeypot_client::mock::MockClient;
use honeypot_client::mock::board::BIG_TASK;
use honeypot_view::machines::Profile;
use jiff::{SignedDuration, Timestamp};

use super::{keys, set_fixed};

/// Runs on a machine that no longer answers.
pub const SILENT: &str = "t-azure";
/// On the machine that answers: the large task, one that waits for the human, one that is over.
const READY: [&str; 3] = [BIG_TASK, "t-csv", "t-journal"];

fn shows_machines(screen: Option<&str>) -> bool {
    screen.is_some_and(|name| name.contains("machine"))
}

/// This computer: the tasks of the other machines are not here.
pub fn home(mock: MockClient, screen: Option<&str>) -> MockClient {
    if !shows_machines(screen) {
        return mock;
    }
    mock.without_tasks(&[&READY[..], &[SILENT]].concat())
}

pub fn start(screen: Option<&str>) {
    keys::keep_in_memory();
    if !shows_machines(screen) {
        return;
    }
    let machine = |name: &str, os: &str, tasks: &[&str], state: LinkState, ago: i64| {
        let info = MachineInfo {
            id: format!("demo-{name}").as_str().into(),
            name: name.into(),
            os: os.into(),
        };
        let profile = Profile {
            id: info.id.clone(),
            name: name.into(),
            url: "http://127.0.0.1:7421".into(),
            os: os.into(),
        };
        let silent = state != LinkState::Ready;
        let view = LinkView {
            state,
            heard: Some(Timestamp::now() - SignedDuration::from_mins(ago)),
            machine: Some(info),
            next_try: silent.then(|| Instant::now() + Duration::from_secs(20)),
        };
        let mock = MockClient::new().holding(tasks);
        // Each machine has some of the projects.
        let mock = match name {
            "macbook" => mock.with_projects(&["honeypot", "site-web"]),
            _ if screen == Some("projects-machines") => {
                mock.with_projects(&["honeypot", "inwink-front", "site-web", "api"])
            }
            _ => mock,
        };
        let client = Arc::new(if screen == Some("new-task-machines-refused") {
            mock.without_access()
        } else {
            mock
        });
        (profile, MachineLink::fixed(client, view))
    };
    let old = LinkState::Broken(Trouble::ServiceTooOld("0.1.0".into()));
    let silent = LinkState::Broken(Trouble::Silent);
    set_fixed(vec![
        machine("atelier", "linux", &READY, LinkState::Ready, 0),
        machine("serveur-bureau", "linux", &[], old, 0),
        machine("macbook", "macos", &[SILENT], silent, 12),
    ]);
}
