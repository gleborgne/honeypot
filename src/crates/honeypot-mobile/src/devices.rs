//! The paired phones, in one file of the data folder. What opens the gateway is
//! never written: only its SHA-256.

use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use honeypot_core::DeviceId;
use honeypot_core::mobile::{MobileChannel, MobileDevice};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use honeypot_store::{private_file, secret};

use crate::push;

/// The last sign of life is written at most this often.
const SEEN_EVERY: SignedDuration = SignedDuration::from_mins(5);

#[derive(Debug, thiserror::Error)]
pub enum DevicesError {
    #[error(transparent)]
    NoRandom(#[from] secret::NoRandom),
    #[error("the list of phones cannot be written: {0}")]
    Write(#[from] io::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    device: MobileDevice,
    token_sha256: String,
    key_sha256: String,
    /// Its notifications, once it asked for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    push: Option<StoredPush>,
    /// Out already, but the file may still name it: a restart would let it in again.
    #[serde(skip)]
    denied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPush {
    /// Signs the calls to this phone, and nothing else.
    key: String,
    /// `None`: the browser has not subscribed yet, or no longer does.
    endpoint: Option<String>,
}

/// A phone to tell.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct PushTo {
    pub device: String,
    pub endpoint: String,
    pub key: String,
}

/// What a phone proves itself with. Both halves are needed, everywhere.
pub struct Credential {
    /// In its cookie, which every port of the host receives.
    pub token: String,
    /// In the storage of the page, which belongs to its origin.
    pub key: String,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    devices: Vec<Stored>,
}

pub struct Devices {
    /// `None`: kept in memory only (the demo).
    path: Option<PathBuf>,
    list: Mutex<Vec<Stored>>,
}

impl Devices {
    pub fn in_memory() -> Self {
        Self {
            path: None,
            list: Mutex::default(),
        }
    }

    /// Reads the file. One that cannot be read lets nobody in, and is kept aside. One that others
    /// could have written lets nobody in either.
    pub fn load(path: PathBuf) -> Self {
        let list = match private_file::read(&path) {
            Ok(Some(bytes)) => Self::read(&path, &bytes),
            Ok(None) => Vec::new(),
            Err(error) => {
                tracing::error!(%error, "the list of phones cannot be read");
                Vec::new()
            }
        };
        Self {
            path: Some(path),
            list: Mutex::new(list),
        }
    }

    fn read(path: &std::path::Path, bytes: &[u8]) -> Vec<Stored> {
        match serde_json::from_slice::<File>(bytes) {
            Ok(file) => file.devices,
            Err(error) => {
                tracing::error!(%error, "the list of phones is unreadable: every phone must pair again");
                let aside = path.with_extension("json.unreadable");
                let _ = std::fs::rename(path, aside);
                Vec::new()
            }
        }
    }

    fn list(&self) -> MutexGuard<'_, Vec<Stored>> {
        self.list.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn save(&self, list: &[Stored]) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let devices = list.iter().filter(|stored| !stored.denied).cloned();
        let file = File {
            devices: devices.collect(),
        };
        private_file::write(path, &serde_json::to_vec_pretty(&file)?)
    }

    /// Adds a phone. Its credential is given once.
    pub fn add(
        &self,
        name: &str,
        channel: MobileChannel,
        now: Timestamp,
    ) -> Result<(MobileDevice, Credential), DevicesError> {
        let (token, key) = (secret::token()?, secret::token()?);
        let device = MobileDevice {
            id: DeviceId::new().to_string(),
            name: name.to_owned(),
            channel,
            paired_at: now,
            last_seen_at: Some(now),
        };
        let mut list = self.list();
        let mut next = list.clone();
        next.push(Stored {
            device: device.clone(),
            token_sha256: secret::sha256_hex(&token),
            key_sha256: secret::sha256_hex(&key),
            push: None,
            denied: false,
        });
        self.save(&next)?;
        *list = next;
        Ok((device, Credential { token, key }))
    }

    /// The phone of these two halves, on the channel it was paired on, and notes that it was seen.
    pub fn of(
        &self,
        token: &str,
        key: &str,
        channel: MobileChannel,
        now: Timestamp,
    ) -> Option<MobileDevice> {
        let (token, key) = (secret::sha256_hex(token), secret::sha256_hex(key));
        let mut list = self.list();
        let at = list.iter().position(|stored| {
            let same = stored.token_sha256.as_bytes().ct_eq(token.as_bytes())
                & stored.key_sha256.as_bytes().ct_eq(key.as_bytes());
            bool::from(same) && stored.device.channel == channel && !stored.denied
        })?;
        let old = list[at].device.last_seen_at;
        if old.is_none_or(|old| now.duration_since(old) >= SEEN_EVERY) {
            list[at].device.last_seen_at = Some(now);
            if let Err(error) = self.save(&list) {
                tracing::warn!(%error, "the last sign of life of a phone was not written");
            }
        }
        Some(list[at].device.clone())
    }

    /// The id of the phone of a cookie. Proves nothing: only good for taking a phone out.
    pub fn id_of_token(&self, token: &str, channel: MobileChannel) -> Option<String> {
        let token = secret::sha256_hex(token);
        let list = self.list();
        let mut same = list.iter().filter(|stored| {
            bool::from(stored.token_sha256.as_bytes().ct_eq(token.as_bytes()))
                && stored.device.channel == channel
        });
        same.next().map(|stored| stored.device.id.clone())
    }

    /// Is this phone still welcome?
    pub fn contains(&self, id: &str) -> bool {
        let list = self.list();
        list.iter().any(|s| s.device.id == id && !s.denied)
    }

    /// Refuses a phone from now on. [`Self::settle`] then forgets it for good. `false`: there is
    /// no such phone.
    pub fn deny(&self, id: &str) -> bool {
        let mut list = self.list();
        let phone = list.iter_mut().find(|stored| stored.device.id == id);
        phone.map(|stored| stored.denied = true).is_some()
    }

    /// Writes the file without the denied phones, and gives those it now forgets for good. When it
    /// cannot be written they stay in the list, still refused: the person sees them, and may try
    /// again.
    pub fn settle(&self) -> io::Result<Vec<MobileDevice>> {
        let mut list = self.list();
        if !list.iter().any(|stored| stored.denied) {
            return Ok(Vec::new());
        }
        self.save(&list)?;
        let (gone, kept) = list.drain(..).partition(|stored| stored.denied);
        *list = kept;
        Ok(Vec::into_iter(gone).map(|stored| stored.device).collect())
    }

    /// Changes the notifications of a phone. `None`: there is no such phone.
    fn change_push<T>(
        &self,
        id: &str,
        change: impl FnOnce(&mut Option<StoredPush>) -> T,
    ) -> io::Result<Option<T>> {
        let mut list = self.list();
        let mut next = list.clone();
        let phone = next.iter_mut().find(|s| s.device.id == id && !s.denied);
        let Some(phone) = phone else {
            return Ok(None);
        };
        let done = change(&mut phone.push);
        self.save(&next)?;
        *list = next;
        Ok(Some(done))
    }

    /// The key the calls to this phone are signed with, made the first time.
    pub(crate) fn push_key(&self, id: &str) -> Result<Option<String>, DevicesError> {
        let new = push::new_key()?;
        Ok(self.change_push(id, |push| {
            let kept = push.get_or_insert(StoredPush {
                key: new,
                endpoint: None,
            });
            kept.key.clone()
        })?)
    }

    /// `false`: there is no such phone, or it has no key.
    pub(crate) fn start_push(&self, id: &str, endpoint: &str) -> io::Result<bool> {
        let started = self.change_push(id, |push| {
            let kept = push.as_mut();
            kept.map(|push| push.endpoint = Some(endpoint.to_owned()))
                .is_some()
        })?;
        Ok(started.unwrap_or_default())
    }

    /// `only`: unless the phone gave another address meanwhile.
    pub(crate) fn stop_push(&self, id: &str, only: Option<&str>) -> io::Result<()> {
        self.change_push(id, |push| {
            let there = push.as_ref().and_then(|push| push.endpoint.as_deref());
            if only.is_none() || only == there {
                *push = None;
            }
        })?;
        Ok(())
    }

    pub(crate) fn is_told(&self, id: &str) -> bool {
        self.push_targets().iter().any(|to| to.device == id)
    }

    pub(crate) fn push_targets(&self) -> Vec<PushTo> {
        let list = self.list();
        let told = list.iter().filter(|stored| !stored.denied);
        told.filter_map(|stored| {
            let push = stored.push.as_ref()?;
            Some(PushTo {
                device: stored.device.id.clone(),
                endpoint: push.endpoint.clone()?,
                key: push.key.clone(),
            })
        })
        .collect()
    }

    /// Latest paired first.
    pub fn all(&self) -> Vec<MobileDevice> {
        let mut all: Vec<_> = self.list().iter().map(|s| s.device.clone()).collect();
        all.sort_by_key(|device| std::cmp::Reverse(device.paired_at));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MobileChannel::{Lan, Tailscale};

    fn now() -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_hours(9)
    }

    #[test]
    fn a_phone_survives_a_restart_and_what_opens_is_not_in_the_file() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("global").join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, Credential { token, key }) = devices.add("Pixel", Lan, now()).expect("add");
        let text = std::fs::read_to_string(&path).expect("file");
        for half in [&token, &key] {
            assert!(!text.contains(half) && text.contains(&secret::sha256_hex(half)));
        }
        let again = Devices::load(path);
        assert_eq!(again.of(&token, &key, Lan, now()), Some(device));
        let halves = [
            (token.as_str(), "other"),
            (&token, ""),
            (&token, &token),
            ("other", &key),
            ("", &key),
            (&key, &token),
            ("", ""),
        ];
        for (token, key) in halves {
            assert_eq!(again.of(token, key, Lan, now()), None);
        }
    }

    #[test]
    fn a_phone_belongs_to_its_channel() {
        let devices = Devices::in_memory();
        let (_, given) = devices.add("Pixel", Lan, now()).expect("add");
        let there = devices.of(&given.token, &given.key, Tailscale, now());
        assert_eq!(there, None);
    }

    #[test]
    fn a_removed_phone_is_gone_for_good() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, given) = devices.add("Pixel", Lan, now()).expect("add");
        assert!(devices.deny(&device.id));
        assert_eq!(
            devices.settle().expect("written"),
            std::slice::from_ref(&device)
        );
        assert!(!devices.deny(&device.id));
        assert_eq!(devices.of(&given.token, &given.key, Lan, now()), None);
        assert!(Devices::load(path).all().is_empty());
    }

    #[test]
    fn a_phone_that_could_not_be_forgotten_is_out_and_still_listed() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, given) = devices.add("Pixel", Lan, now()).expect("add");
        let written = std::fs::read(&path).expect("file");
        // A folder in the place of the file: nothing can be written there.
        std::fs::remove_file(&path).expect("removed");
        std::fs::create_dir(&path).expect("folder");
        std::fs::write(path.join("x"), "x").expect("full");

        assert!(devices.deny(&device.id) && devices.settle().is_err());
        assert_eq!(devices.of(&given.token, &given.key, Lan, now()), None);
        assert!(!devices.contains(&device.id));
        assert_eq!(devices.all().len(), 1, "it can be tried again");

        std::fs::remove_dir_all(&path).expect("removed");
        std::fs::write(&path, written).expect("the old file");
        assert!(devices.deny(&device.id));
        assert_eq!(devices.settle().expect("written"), [device]);
        assert!(devices.all().is_empty() && Devices::load(path).all().is_empty());
    }

    #[test]
    fn another_change_of_the_file_does_not_bring_a_denied_phone_back() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, _) = devices.add("Lost", Lan, now()).expect("add");
        assert!(devices.deny(&device.id));
        devices.add("New", Lan, now()).expect("add");
        let names = |all: Vec<MobileDevice>| all.into_iter().map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(names(Devices::load(path).all()), ["New"]);
    }

    #[test]
    fn an_unreadable_file_lets_nobody_in_and_is_kept() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        private_file::write(&path, b"{ not json").expect("write");
        assert!(Devices::load(path.clone()).all().is_empty());
        assert!(!path.exists());
        assert!(dir.path().join("phones.json.unreadable").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_list_others_could_write_lets_nobody_in() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("dir");
        let global = dir.path().join("global");
        let path = global.join("phones.json");
        let devices = Devices::load(path.clone());
        let (_, given) = devices.add("Theirs", Lan, now()).expect("add");
        let set = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&global, mode).expect("mode");
        };
        // The global journal made the folder first, before any phone was paired.
        set(0o775);
        let planted = Devices::load(path.clone());
        assert_eq!(planted.of(&given.token, &given.key, Lan, now()), None);
        assert!(planted.all().is_empty());
        set(0o700);
        assert_eq!(Devices::load(path).all().len(), 1);
    }

    #[test]
    fn a_sign_of_life_is_kept_every_few_minutes() {
        let devices = Devices::in_memory();
        let (_, given) = devices.add("Pixel", Lan, now()).expect("add");
        let seen = |at| {
            let phone = devices.of(&given.token, &given.key, Lan, at);
            phone.and_then(|d| d.last_seen_at)
        };
        assert_eq!(seen(now() + SignedDuration::from_mins(1)), Some(now()));
        let later = now() + SignedDuration::from_mins(6);
        assert_eq!(seen(later), Some(later));
    }
}
