//! What the online repositories said lately. The launch box asks at each choice of the human, and
//! an online repository answers in seconds: it is asked once for all of them.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use honeypot_git::{Asked, LocalCopy, Repo};

use crate::core::lock;

/// How long an answer is good. What starts is the commit shown, not the latest one: an older
/// answer never starts anything else than what was read.
const FRESH: Duration = Duration::from_secs(45);
/// How long a preview may wait for the commits of a repository.
const FETCH_LIMIT: Duration = Duration::from_secs(25);

/// By path of the copy.
#[derive(Default)]
pub(crate) struct OnlineDesk {
    asked: Mutex<HashMap<String, (Instant, Asked)>>,
    origins: Mutex<HashMap<String, (Instant, Option<String>)>>,
}

impl OnlineDesk {
    /// Compares a copy with its online repository, asked now when nothing fresh is known or with
    /// `again`. Waits on the network: never on an async thread.
    pub fn compare(&self, path: &str, again: bool) -> honeypot_git::Result<LocalCopy> {
        let repo = Repo::open(path)?;
        let known = (!again).then(|| fresh(&self.asked, path)).flatten();
        let asked = match known {
            Some(asked) => asked,
            None => {
                let asked = repo.ask_online(FETCH_LIMIT)?;
                lock(&self.asked).insert(path.to_owned(), (Instant::now(), asked.clone()));
                asked
            }
        };
        repo.compare_online(asked)
    }

    /// The online repository of a copy, without any secret (`github.com/acme/app`). `None` when it
    /// has none, or is no repository.
    pub fn origin(&self, path: &str) -> Option<String> {
        if let Some(known) = fresh(&self.origins, path) {
            return known;
        }
        let url = Repo::open(path).ok()?.online_url().ok()?;
        let origin = url.and_then(|url| honeypot_workspace::remote::origin_of(&url));
        lock(&self.origins).insert(path.to_owned(), (Instant::now(), origin.clone()));
        origin
    }

    /// Something was sent there.
    pub fn forget(&self, path: &str) {
        lock(&self.asked).remove(path);
    }
}

fn fresh<T: Clone>(known: &Mutex<HashMap<String, (Instant, T)>>, path: &str) -> Option<T> {
    let known = lock(known);
    let (at, value) = known.get(path)?;
    (at.elapsed() < FRESH).then(|| value.clone())
}
