//! The key of each other machine: who holds it runs commands there. It never goes in
//! `desktop-prefs.json`, which is an ordinary file.
//!
//! Windows keeps it in its Credential Manager. Elsewhere it is a file of the data folder that only
//! this user reads, as the key of the service of this computer.

use std::collections::BTreeMap;
use std::io;
use std::sync::{Mutex, MutexGuard};

use honeypot_core::MachineId;

/// The keys of a run that must leave the computer as it is (demo, tests).
static IN_MEMORY: Mutex<Option<BTreeMap<MachineId, String>>> = Mutex::new(None);

fn in_memory() -> MutexGuard<'static, Option<BTreeMap<MachineId, String>>> {
    IN_MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

/// From now on the keys last for the run only, and nothing is written.
pub fn keep_in_memory() {
    in_memory().get_or_insert_default();
}

pub fn read(machine: &MachineId) -> Option<String> {
    if let Some(keys) = in_memory().as_ref() {
        return keys.get(machine).cloned();
    }
    system::read(machine.as_str())
}

pub fn keep(machine: &MachineId, key: &str) -> io::Result<()> {
    if let Some(keys) = in_memory().as_mut() {
        keys.insert(machine.clone(), key.to_owned());
        return Ok(());
    }
    system::keep(machine.as_str(), key)
}

/// A key that is not there is already forgotten.
pub fn forget(machine: &MachineId) -> io::Result<()> {
    if let Some(keys) = in_memory().as_mut() {
        keys.remove(machine);
        return Ok(());
    }
    system::forget(machine.as_str())
}

#[cfg(windows)]
mod system {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::*;

    use crate::identity::wide;

    /// What the person sees in the Credential Manager.
    fn target(machine: &str) -> Vec<u16> {
        wide(&format!("HoneyPot/machine/{machine}"))
    }

    pub fn keep(machine: &str, key: &str) -> io::Result<()> {
        let mut target = target(machine);
        let mut user = wide("HoneyPot");
        let mut blob = key.as_bytes().to_vec();
        // SAFETY: a plain C structure, for which all zeros is a valid value (null pointers).
        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_mut_ptr();
        credential.UserName = user.as_mut_ptr();
        credential.CredentialBlob = blob.as_mut_ptr();
        credential.CredentialBlobSize = blob.len() as u32;
        // Stays after the session, on this computer only.
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        // SAFETY: the texts end with a zero, the size is the one of the blob, and all of them
        // outlive the call.
        match unsafe { CredWriteW(&credential, 0) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }

    pub fn read(machine: &str) -> Option<String> {
        let target = target(machine);
        let mut found: *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: `target` ends with a zero and `found` is ours.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            return None;
        }
        // SAFETY: the call worked: `found` points to a credential whose blob has this size (null
        // when empty), and it stays valid until `CredFree`, called once.
        let blob = unsafe {
            let (blob, size) = ((*found).CredentialBlob, (*found).CredentialBlobSize);
            let bytes = if blob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(blob, size as usize).to_vec()
            };
            CredFree(found.cast());
            bytes
        };
        String::from_utf8(blob).ok()
    }

    pub fn forget(machine: &str) -> io::Result<()> {
        let target = target(machine);
        // SAFETY: `target` ends with a zero.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
            return Ok(());
        }
        Err(error)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_credential_manager_keeps_a_key_until_it_is_forgotten() {
            let machine = format!("test-{}", honeypot_core::MachineId::new());
            assert_eq!(read(&machine), None);
            keep(&machine, "first").unwrap();
            keep(&machine, "second").unwrap();
            let kept = read(&machine);
            forget(&machine).unwrap();
            assert_eq!(kept.as_deref(), Some("second"));
            assert_eq!(read(&machine), None);
            forget(&machine).unwrap();
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::collections::BTreeMap;
    use std::io::{self, Write};
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        let layout = crate::service_process::data_layout()?;
        Some(layout.root().join("machine-keys.json"))
    }

    fn all() -> BTreeMap<String, String> {
        let text = file().and_then(|path| std::fs::read_to_string(path).ok());
        text.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Written beside, then put in place: the file is never half written, nor readable by others.
    fn write(keys: &BTreeMap<String, String>) -> io::Result<()> {
        let path = file().ok_or(io::ErrorKind::NotFound)?;
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let beside = path.with_extension("json.new");
        let _ = std::fs::remove_file(&beside);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = options.open(&beside)?;
        out.write_all(serde_json::to_string(keys)?.as_bytes())?;
        out.sync_all()?;
        std::fs::rename(beside, path)
    }

    pub fn read(machine: &str) -> Option<String> {
        all().remove(machine)
    }

    pub fn keep(machine: &str, key: &str) -> io::Result<()> {
        let mut keys = all();
        keys.insert(machine.to_owned(), key.to_owned());
        write(&keys)
    }

    pub fn forget(machine: &str) -> io::Result<()> {
        let mut keys = all();
        if keys.remove(machine).is_none() {
            return Ok(());
        }
        write(&keys)
    }
}
