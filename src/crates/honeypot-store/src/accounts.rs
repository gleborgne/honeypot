//! `accounts.json`: the accounts HoneyPot added to a harness (spec §14).
//!
//! An account is a name and a folder of the data folder. Its sign-in stays in that folder,
//! where the harness wrote it: HoneyPot never reads it, and keeps nothing secret here.
//!
//! The sign-in of the machine is always one of the accounts, without an id. The order is the
//! one of an automatic switch.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use honeypot_core::HarnessKind;
use serde::{Deserialize, Serialize};

use crate::{DataLayout, read_json, write_json};

const VERSION: u32 = 1;
const MAX_NAME: usize = 32;

/// One account of a harness.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownAccount {
    /// What names it in a quota key (`work` in `claude/work`) and its folder. It never
    /// changes. `None`: the sign-in of the machine.
    pub id: Option<String>,
    /// What the person calls it.
    pub name: Option<String>,
}

/// The accounts of one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HarnessBook {
    pub accounts: Vec<KnownAccount>,
    /// The account of the new agents. `None`: the sign-in of the machine.
    pub default: Option<String>,
    /// Goes on with the next account when one has no credit left.
    pub auto_switch: bool,
}

impl Default for HarnessBook {
    fn default() -> Self {
        Self {
            accounts: vec![KnownAccount::default()],
            default: None,
            auto_switch: false,
        }
    }
}

impl HarnessBook {
    pub fn get(&self, id: Option<&str>) -> Option<&KnownAccount> {
        self.accounts.iter().find(|a| a.id.as_deref() == id)
    }

    fn position(&self, id: Option<&str>) -> Result<usize, AccountsError> {
        self.accounts
            .iter()
            .position(|a| a.id.as_deref() == id)
            .ok_or(AccountsError::Unknown)
    }

    /// What a file edited by hand may have broken.
    fn repair(&mut self) {
        if self.get(None).is_none() {
            self.accounts.insert(0, KnownAccount::default());
        }
        if self.get(self.default.as_deref()).is_none() {
            self.default = None;
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AccountsError {
    #[error("a name has 1 to {MAX_NAME} characters on one line")]
    Name,
    #[error("another account has this name")]
    NameTaken,
    #[error("no such account")]
    Unknown,
    #[error("the sign-in of the machine cannot be renamed or removed")]
    Machine,
    #[error("writing the accounts: {0}")]
    Io(#[from] io::Error),
}

impl AccountsError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Name => "invalid_account_name",
            Self::NameTaken => "account_name_taken",
            Self::Unknown => "unknown_account",
            Self::Machine => "machine_account",
            Self::Io(_) => "accounts_io",
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    version: u32,
    harnesses: BTreeMap<String, HarnessBook>,
}

/// The accounts of every harness.
#[derive(Debug)]
pub struct AccountBook {
    path: PathBuf,
    folders: PathBuf,
    harnesses: BTreeMap<String, HarnessBook>,
}

impl AccountBook {
    /// A file that cannot be read is kept beside, and the machine starts with its own sign-ins.
    pub fn open(layout: &DataLayout) -> Self {
        let path = layout.root().join("accounts.json");
        let file: File = match read_json(&path) {
            Ok(file) => file.unwrap_or_default(),
            Err(e) => {
                let kept = path.with_extension("json.broken");
                tracing::error!(error = %e, kept = %kept.display(), "the accounts are not readable");
                if let Err(e) = std::fs::copy(&path, &kept) {
                    tracing::error!(error = %e, "cannot keep the broken file");
                }
                File::default()
            }
        };
        let mut harnesses = file.harnesses;
        harnesses.values_mut().for_each(HarnessBook::repair);
        Self {
            path,
            folders: layout.root().join("accounts"),
            harnesses,
        }
    }

    pub fn harness(&self, harness: HarnessKind) -> HarnessBook {
        self.harnesses
            .get(&harness.to_string())
            .cloned()
            .unwrap_or_default()
    }

    /// Where the harness keeps everything about an added account.
    pub fn folder(&self, harness: HarnessKind, id: &str) -> PathBuf {
        self.folders.join(harness.to_string()).join(id)
    }

    /// Adds an account, last in the order. Returns its id.
    pub fn add(&mut self, harness: HarnessKind, name: &str) -> Result<String, AccountsError> {
        let mut book = self.harness(harness);
        let name = checked_name(&book, name, None)?;
        let id = self.free_id(harness, &book, &name);
        std::fs::create_dir_all(self.folder(harness, &id))?;
        book.accounts.push(KnownAccount {
            id: Some(id.clone()),
            name: Some(name),
        });
        self.save(harness, book)?;
        Ok(id)
    }

    pub fn rename(
        &mut self,
        harness: HarnessKind,
        id: Option<&str>,
        name: &str,
    ) -> Result<(), AccountsError> {
        let id = id.ok_or(AccountsError::Machine)?;
        let mut book = self.harness(harness);
        let at = book.position(Some(id))?;
        book.accounts[at].name = Some(checked_name(&book, name, Some(id))?);
        self.save(harness, book)
    }

    /// Forgets an account. Its folder is left to the caller.
    pub fn remove(&mut self, harness: HarnessKind, id: Option<&str>) -> Result<(), AccountsError> {
        let id = id.ok_or(AccountsError::Machine)?;
        let mut book = self.harness(harness);
        let at = book.position(Some(id))?;
        book.accounts.remove(at);
        if book.default.as_deref() == Some(id) {
            book.default = None;
        }
        if book.accounts.len() == 1 {
            book.auto_switch = false;
        }
        self.save(harness, book)
    }

    pub fn set_default(
        &mut self,
        harness: HarnessKind,
        id: Option<&str>,
    ) -> Result<(), AccountsError> {
        let mut book = self.harness(harness);
        book.position(id)?;
        book.default = id.map(str::to_owned);
        self.save(harness, book)
    }

    /// Moves an account in the order, one place up or down. At the end of the list: nothing.
    pub fn shift(
        &mut self,
        harness: HarnessKind,
        id: Option<&str>,
        up: bool,
    ) -> Result<(), AccountsError> {
        let mut book = self.harness(harness);
        let from = book.position(id)?;
        let to = if up {
            from.saturating_sub(1)
        } else {
            (from + 1).min(book.accounts.len() - 1)
        };
        book.accounts.swap(from, to);
        self.save(harness, book)
    }

    pub fn set_auto_switch(&mut self, harness: HarnessKind, on: bool) -> Result<(), AccountsError> {
        let mut book = self.harness(harness);
        book.auto_switch = on;
        self.save(harness, book)
    }

    /// Letters and digits of the name. A folder that stayed behind is never used again: it may
    /// hold the sign-in of another account.
    fn free_id(&self, harness: HarnessKind, book: &HarnessBook, name: &str) -> String {
        let mut base = String::new();
        for c in name.to_lowercase().chars() {
            if c.is_ascii_alphanumeric() {
                base.push(c);
            } else if !base.is_empty() && !base.ends_with('-') {
                base.push('-');
            }
        }
        let base = match base.trim_end_matches('-') {
            "" => "account",
            base => base,
        };
        let free = |id: &str| book.get(Some(id)).is_none() && !self.folder(harness, id).exists();
        if free(base) {
            return base.to_owned();
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|id| free(id))
            .unwrap_or_default()
    }

    /// The memory follows the file: a failed write changes nothing.
    fn save(&mut self, harness: HarnessKind, book: HarnessBook) -> Result<(), AccountsError> {
        let mut harnesses = self.harnesses.clone();
        harnesses.insert(harness.to_string(), book);
        let file = File {
            version: VERSION,
            harnesses,
        };
        write_json(&self.path, &file)?;
        self.harnesses = file.harnesses;
        Ok(())
    }
}

fn checked_name(
    book: &HarnessBook,
    name: &str,
    but: Option<&str>,
) -> Result<String, AccountsError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return Err(AccountsError::Name);
    }
    let folded = name.to_lowercase();
    let taken = book.accounts.iter().any(|a| {
        a.id.as_deref() != but && a.name.as_ref().is_some_and(|n| n.to_lowercase() == folded)
    });
    if taken {
        return Err(AccountsError::NameTaken);
    }
    Ok(name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: HarnessKind = HarnessKind::Claude;

    fn book() -> (tempfile::TempDir, AccountBook) {
        let dir = tempfile::tempdir().unwrap();
        let book = AccountBook::open(&DataLayout::new(dir.path()));
        (dir, book)
    }

    fn ids(book: &AccountBook) -> Vec<Option<String>> {
        let accounts = book.harness(CLAUDE).accounts;
        accounts.into_iter().map(|a| a.id).collect()
    }

    #[test]
    fn the_sign_in_of_the_machine_is_there_with_nothing_to_do() {
        let (dir, book) = book();
        assert_eq!(book.harness(CLAUDE), HarnessBook::default());
        assert!(!dir.path().join("accounts.json").exists());
    }

    #[test]
    fn accounts_survive_a_restart() {
        let (dir, mut book) = book();
        assert_eq!(book.add(CLAUDE, " Équipe  A ").unwrap(), "quipe-a");
        assert_eq!(book.add(CLAUDE, "日本").unwrap(), "account");
        book.set_default(CLAUDE, Some("quipe-a")).unwrap();
        book.set_auto_switch(CLAUDE, true).unwrap();
        book.shift(CLAUDE, Some("account"), true).unwrap();
        book.rename(CLAUDE, Some("account"), "Perso").unwrap();
        assert!(book.folder(CLAUDE, "quipe-a").is_dir());

        let again = AccountBook::open(&DataLayout::new(dir.path()));
        assert_eq!(again.harness(CLAUDE), book.harness(CLAUDE));
        assert_eq!(
            ids(&again),
            [None, Some("account".into()), Some("quipe-a".into())]
        );
        let harness = again.harness(CLAUDE);
        assert_eq!(harness.accounts[1].name.as_deref(), Some("Perso"));
        assert!(harness.auto_switch);
        assert_eq!(again.harness(HarnessKind::Codex), HarnessBook::default());
    }

    #[test]
    fn names_are_checked() {
        let (_dir, mut book) = book();
        for bad in ["", "  ", "a\nb", &"x".repeat(33)] {
            assert!(matches!(book.add(CLAUDE, bad), Err(AccountsError::Name)));
        }
        book.add(CLAUDE, "Work").unwrap();
        assert!(matches!(
            book.add(CLAUDE, "work"),
            Err(AccountsError::NameTaken)
        ));
        book.rename(CLAUDE, Some("work"), "WORK").unwrap();
        // Another harness has its own names.
        book.add(HarnessKind::Codex, "Work").unwrap();
    }

    #[test]
    fn a_removed_account_leaves_nothing_behind() {
        let (_dir, mut book) = book();
        book.add(CLAUDE, "Work").unwrap();
        book.set_default(CLAUDE, Some("work")).unwrap();
        book.set_auto_switch(CLAUDE, true).unwrap();
        book.remove(CLAUDE, Some("work")).unwrap();
        assert_eq!(book.harness(CLAUDE), HarnessBook::default());
        assert!(matches!(
            book.remove(CLAUDE, None),
            Err(AccountsError::Machine)
        ));
        // Its folder is still there: the next account of this name gets another one.
        assert_eq!(book.add(CLAUDE, "Work").unwrap(), "work-2");
    }

    #[test]
    fn a_broken_file_is_kept_beside() {
        let (dir, mut book) = book();
        book.add(CLAUDE, "Work").unwrap();
        std::fs::write(dir.path().join("accounts.json"), "{ nothing").unwrap();
        let book = AccountBook::open(&DataLayout::new(dir.path()));
        assert_eq!(ids(&book), [None]);
        assert!(dir.path().join("accounts.json.broken").exists());
    }
}
