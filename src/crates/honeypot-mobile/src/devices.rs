//! The paired phones, in one file of the data folder. A token is never written: only its SHA-256.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use honeypot_core::DeviceId;
use honeypot_core::mobile::{MobileChannel, MobileDevice};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::secret;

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

    /// Reads the file. One that cannot be read lets nobody in, and is kept aside.
    pub fn load(path: PathBuf) -> Self {
        let list = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<File>(&bytes) {
                Ok(file) => file.devices,
                Err(error) => {
                    tracing::error!(%error, "the list of phones is unreadable: every phone must pair again");
                    let aside = path.with_extension("json.unreadable");
                    let _ = std::fs::rename(&path, aside);
                    Vec::new()
                }
            },
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::error!(%error, "the list of phones cannot be read");
                }
                Vec::new()
            }
        };
        Self {
            path: Some(path),
            list: Mutex::new(list),
        }
    }

    fn list(&self) -> MutexGuard<'_, Vec<Stored>> {
        self.list.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn save(&self, list: &[Stored]) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let file = File {
            devices: list.to_vec(),
        };
        replace(path, &serde_json::to_vec_pretty(&file)?)
    }

    /// Adds a phone. The token is returned once, for its cookie.
    pub fn add(
        &self,
        name: &str,
        channel: MobileChannel,
        now: Timestamp,
    ) -> Result<(MobileDevice, String), DevicesError> {
        let token = secret::token()?;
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
        });
        self.save(&next)?;
        *list = next;
        Ok((device, token))
    }

    /// The phone of this token, on the channel it was paired on, and notes that it was seen.
    pub fn of_token(
        &self,
        token: &str,
        channel: MobileChannel,
        now: Timestamp,
    ) -> Option<MobileDevice> {
        let sha = secret::sha256_hex(token);
        let mut list = self.list();
        let at = list.iter().position(|stored| {
            bool::from(stored.token_sha256.as_bytes().ct_eq(sha.as_bytes()))
                && stored.device.channel == channel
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

    pub fn contains(&self, id: &str) -> bool {
        self.list().iter().any(|stored| stored.device.id == id)
    }

    /// Forgets a phone. Its token stops working even when the file cannot be written.
    pub fn remove(&self, id: &str) -> io::Result<bool> {
        let mut list = self.list();
        let before = list.len();
        list.retain(|stored| stored.device.id != id);
        if list.len() == before {
            return Ok(false);
        }
        self.save(&list)?;
        Ok(true)
    }

    /// Latest paired first.
    pub fn all(&self) -> Vec<MobileDevice> {
        let mut all: Vec<_> = self.list().iter().map(|s| s.device.clone()).collect();
        all.sort_by_key(|device| std::cmp::Reverse(device.paired_at));
        all
    }
}

/// Writes beside, then renames: a crash never leaves half a list.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let beside = path.with_extension("json.new");
    let mut file = std::fs::File::create(&beside)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&beside, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use MobileChannel::{Lan, Tailscale};

    fn now() -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_hours(9)
    }

    #[test]
    fn a_phone_survives_a_restart_and_its_token_is_not_in_the_file() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("global").join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, token) = devices.add("Pixel", Lan, now()).expect("add");
        let text = std::fs::read_to_string(&path).expect("file");
        assert!(!text.contains(&token) && text.contains(&secret::sha256_hex(&token)));
        let again = Devices::load(path);
        assert_eq!(again.of_token(&token, Lan, now()), Some(device));
        assert_eq!(again.of_token("other", Lan, now()), None);
        assert_eq!(again.of_token("", Lan, now()), None);
    }

    #[test]
    fn a_phone_belongs_to_its_channel() {
        let devices = Devices::in_memory();
        let (_, token) = devices.add("Pixel", Lan, now()).expect("add");
        assert_eq!(devices.of_token(&token, Tailscale, now()), None);
    }

    #[test]
    fn a_removed_phone_is_gone_for_good() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        let devices = Devices::load(path.clone());
        let (device, token) = devices.add("Pixel", Lan, now()).expect("add");
        assert!(devices.remove(&device.id).expect("remove"));
        assert!(!devices.remove(&device.id).expect("again"));
        assert_eq!(devices.of_token(&token, Lan, now()), None);
        assert!(Devices::load(path).all().is_empty());
    }

    #[test]
    fn an_unreadable_file_lets_nobody_in_and_is_kept() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("phones.json");
        std::fs::write(&path, "{ not json").expect("write");
        assert!(Devices::load(path.clone()).all().is_empty());
        assert!(!path.exists());
        assert!(dir.path().join("phones.json.unreadable").exists());
    }

    #[test]
    fn a_sign_of_life_is_kept_every_few_minutes() {
        let devices = Devices::in_memory();
        let (_, token) = devices.add("Pixel", Lan, now()).expect("add");
        let seen = |at| {
            devices
                .of_token(&token, Lan, at)
                .and_then(|d| d.last_seen_at)
        };
        assert_eq!(seen(now() + SignedDuration::from_mins(1)), Some(now()));
        let later = now() + SignedDuration::from_mins(6);
        assert_eq!(seen(later), Some(later));
    }
}
