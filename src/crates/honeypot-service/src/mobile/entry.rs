//! The entry of HoneyPot in `tailscale serve`. The configuration of Tailscale belongs to the
//! person: HoneyPot removes only what it wrote down as its own, and only while it is still exactly
//! what it set.

use std::io;
use std::path::PathBuf;

use honeypot_mobile::private_file;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::tailscale::{Tailscale, Trouble, ask};

/// HTTPS on `https` under this name, carried to `port` of this PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub https: u16,
    pub port: u16,
}

/// How sure HoneyPot is that an entry is its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Made {
    /// Asked for, and nobody saw it done: someone else may have added the same one since.
    #[default]
    Creating,
    /// Tailscale said that it added it.
    Ours,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    #[serde(flatten)]
    entry: Entry,
    #[serde(default)]
    made: Made,
}

/// What Tailscale holds on the HTTPS port of an entry.
#[derive(Debug, PartialEq, Eq)]
enum Held {
    Nothing,
    /// The entry, nothing more and nothing less.
    Same,
    Other,
}

impl Entry {
    fn target(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Reads `serve status --json`.
    fn held(&self, served: &Value) -> Held {
        let (port, ending) = (self.https.to_string(), format!(":{}", self.https));
        // `tailscale serve` without `--bg`, for as long as its window is open.
        let for_now = served["Foreground"].as_object().into_iter().flatten();
        if for_now.into_iter().any(|(_, s)| !s["TCP"][&port].is_null()) {
            return Held::Other;
        }
        let sites: Vec<_> = (served["Web"].as_object().into_iter().flatten())
            .filter(|(site, _)| site.ends_with(&ending))
            .collect();
        let tcp = &served["TCP"][&port];
        if sites.is_empty() && tcp.is_null() {
            return Held::Nothing;
        }
        let [(site, web)] = sites[..] else {
            return Held::Other;
        };
        // Opened to the whole Internet, it is not what HoneyPot set.
        let public = (served["AllowFunnel"].as_object().into_iter().flatten())
            .any(|(site, open)| site.ends_with(&ending) && open != false);
        let handlers = &web["Handlers"];
        let same = !public
            && site.eq_ignore_ascii_case(&format!("{}{ending}", self.name))
            && tcp["HTTPS"] == true
            && tcp["TCPForward"].is_null()
            && handlers.as_object().is_some_and(|all| all.len() == 1)
            && handlers["/"].as_object().is_some_and(|all| all.len() == 1)
            && handlers["/"]["Proxy"] == self.target().as_str();
        if same { Held::Same } else { Held::Other }
    }

    async fn look(&self, tailscale: &dyn Tailscale) -> Result<Held, Trouble> {
        let said = ask(tailscale, &["serve", "status", "--json"]).await?;
        if !said.ok {
            return Err(Trouble::failed(said.err));
        }
        let served: Value =
            serde_json::from_str(&said.out).map_err(|e| Trouble::failed(e.to_string()))?;
        Ok(self.held(&served))
    }

    async fn change(&self, tailscale: &dyn Tailscale, on: bool) -> Result<(), Trouble> {
        let (https, target) = (format!("--https={}", self.https), self.target());
        let args: &[&str] = if on {
            &["serve", "--bg", &https, &target]
        } else {
            &["serve", &https, "off"]
        };
        let said = ask(tailscale, args).await?;
        if said.ok {
            return Ok(());
        }
        Err(Trouble::failed(format!("{}\n{}", said.err, said.out)))
    }
}

/// The entry HoneyPot added, on disk: it outlives the service, as the entry does. Only one it saw
/// added is ever removed.
pub struct Owned(PathBuf);

impl Owned {
    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    /// Is there an entry to remove, or to look for?
    pub fn is_empty(&self) -> bool {
        self.read().is_none()
    }

    fn read(&self) -> Option<Record> {
        let bytes = private_file::read(&self.0)
            .inspect_err(
                |error| tracing::warn!(%error, "what HoneyPot added to Tailscale cannot be read"),
            )
            .ok()??;
        serde_json::from_slice(&bytes)
            .inspect_err(|error| tracing::warn!(%error, "what HoneyPot added to Tailscale is lost"))
            .ok()
    }

    fn write(&self, entry: &Entry, made: Made) -> Result<(), Trouble> {
        let record = Record {
            entry: entry.clone(),
            made,
        };
        serde_json::to_vec_pretty(&record)
            .map_err(io::Error::from)
            .and_then(|bytes| private_file::write(&self.0, &bytes))
            .map_err(|error| Trouble::failed(error.to_string()))
    }

    fn forget(&self) -> Result<(), Trouble> {
        match std::fs::remove_file(&self.0) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(Trouble::failed(error.to_string()))
            }
            _ => Ok(()),
        }
    }

    /// Adds the entry, unless it is there. One of another program is never replaced, and one the
    /// person made is used without becoming ours.
    pub async fn turn_on(&self, entry: &Entry, tailscale: &dyn Tailscale) -> Result<(), Trouble> {
        // Left by a crash, or this PC got another name, for example.
        let known = |record: Record| record.made == Made::Ours && record.entry == *entry;
        if self.read().is_some_and(|record| !known(record)) {
            self.turn_off(tailscale).await?;
        }
        match entry.look(tailscale).await? {
            Held::Same => return Ok(()),
            Held::Other => {
                self.forget()?;
                return Err(Trouble::failed(format!(
                    "tailscale serve: port {} is already used",
                    entry.https
                )));
            }
            Held::Nothing => {}
        }
        // Before the command: whatever stops the service in between, someone looks at what is there.
        self.write(entry, Made::Creating)?;
        if let Err(trouble) = entry.change(tailscale, true).await {
            // Of no use to the caller: it is looked at again next time.
            let _ = self.turn_off(tailscale).await;
            return Err(trouble);
        }
        if let Err(trouble) = self.write(entry, Made::Ours) {
            // Nobody would know later that it is ours: it goes while we still do.
            entry.change(tailscale, false).await?;
            self.forget()?;
            return Err(trouble);
        }
        Ok(())
    }

    /// Removes the entry HoneyPot added, if there is one. One it only asked for is looked at and
    /// left: it may be the one of someone else. After an error this must be called again.
    pub async fn turn_off(&self, tailscale: &dyn Tailscale) -> Result<(), Trouble> {
        let Some(Record { entry, made }) = self.read() else {
            return Ok(());
        };
        match (entry.look(tailscale).await?, made) {
            (Held::Same, Made::Ours) => entry.change(tailscale, false).await?,
            (Held::Same, Made::Creating) => tracing::warn!(
                name = %entry.name, https = entry.https,
                "nobody saw HoneyPot add this entry of tailscale serve: it is left there"
            ),
            // Changed since, it is no longer ours: it stays, and is forgotten.
            (Held::Nothing | Held::Other, _) => {}
        }
        self.forget()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use serde_json::json;
    use tempfile::TempDir;

    use crate::mobile::tailscale::Said;

    const NAME: &str = "pc.example.ts.net";

    fn entry() -> Entry {
        Entry {
            name: NAME.into(),
            https: 7443,
            port: 7421,
        }
    }

    fn served(name: &str, target: &str) -> Value {
        json!({
            "TCP": { "7443": { "HTTPS": true }, "443": { "HTTPS": true } },
            "Web": {
                format!("{name}:7443"): { "Handlers": { "/": { "Proxy": target } } },
                format!("{name}:443"): { "Handlers": { "/": { "Path": "/srv" } } },
            },
        })
    }

    fn ours() -> Value {
        served(NAME, "http://127.0.0.1:7421")
    }

    #[test]
    fn only_the_exact_entry_is_the_same() {
        assert_eq!(entry().held(&json!({})), Held::Nothing);
        assert_eq!(entry().held(&ours()), Held::Same);
        let with = |path: &str, value: Value| {
            let mut changed = ours();
            *changed.pointer_mut(path).expect("a place") = value;
            changed
        };
        let site = format!("/Web/{NAME}:7443/Handlers");
        let to_us = json!({ "Proxy": "http://127.0.0.1:7421" });
        let mut public = ours();
        public["AllowFunnel"] = json!({ format!("{NAME}:7443"): true });
        let mut two = ours();
        two["Web"]["old.example.ts.net:7443"] = two["Web"][format!("{NAME}:7443")].clone();
        let mut for_now = json!({});
        for_now["Foreground"] = json!({ "session": ours() });
        for other in [
            served(NAME, "http://127.0.0.1:3000"),
            served("old.example.ts.net", "http://127.0.0.1:7421"),
            with(&site, json!({ "/": to_us, "/other": { "Text": "hi" } })),
            with(&site, json!({ "/other": to_us })),
            with("/TCP/7443", json!({ "HTTP": true })),
            json!({ "TCP": { "7443": { "TCPForward": "127.0.0.1:22" } } }),
            public,
            two,
            for_now,
        ] {
            assert_eq!(entry().held(&other), Held::Other, "{other}");
        }
    }

    /// A Tailscale that does what it is told, or fails.
    #[derive(Default)]
    struct Fake {
        served: Mutex<Value>,
        fails: Mutex<bool>,
        /// Not even its status can be read.
        silent: Mutex<bool>,
        /// Silent from the first change that fails.
        dies: bool,
        changes: Mutex<Vec<String>>,
    }

    impl Fake {
        fn holds(&self, served: Value) {
            *self.served.lock().expect("served") = served;
        }

        fn held(&self) -> Value {
            self.served.lock().expect("served").clone()
        }

        fn silent(&self, silent: bool) {
            *self.silent.lock().expect("silent") = silent;
        }

        fn holding(served: Value) -> Self {
            Self {
                served: Mutex::new(served),
                ..Self::default()
            }
        }

        fn fails(&self, fails: bool) {
            *self.fails.lock().expect("fails") = fails;
        }

        fn changes(&self) -> usize {
            self.changes.lock().expect("changes").len()
        }
    }

    #[async_trait]
    impl Tailscale for Fake {
        async fn run(&self, args: &[&str]) -> io::Result<Said> {
            if *self.silent.lock().expect("silent") {
                return Ok(Said::default());
            }
            let mut served = self.served.lock().expect("served");
            if args != ["serve", "status", "--json"] {
                self.changes.lock().expect("changes").push(args.join(" "));
                if *self.fails.lock().expect("fails") {
                    *self.silent.lock().expect("silent") = self.dies;
                    return Ok(Said::default());
                }
                *served = match args {
                    ["serve", "--bg", "--https=7443", target] => super::tests::served(NAME, target),
                    ["serve", "--https=7443", "off"] => json!({}),
                    other => panic!("{other:?}"),
                };
            }
            Ok(Said {
                ok: true,
                out: served.to_string(),
                err: String::new(),
            })
        }
    }

    fn owned() -> (TempDir, Owned) {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("global").join("tailscale-entry.json");
        (dir, Owned::at(path))
    }

    fn ours_of(entry: Entry) -> Record {
        Record {
            entry,
            made: Made::Ours,
        }
    }

    /// The command failed, and nobody could look at what it did.
    async fn unsure() -> (TempDir, Owned, Fake) {
        let (dir, owned) = owned();
        let tailscale = Fake {
            dies: true,
            ..Fake::holding(json!({}))
        };
        tailscale.fails(true);
        assert!(owned.turn_on(&entry(), &tailscale).await.is_err());
        assert!(!owned.is_empty(), "it is looked at again");
        assert!(owned.turn_off(&tailscale).await.is_err());
        assert!(!owned.is_empty(), "it is looked at again");
        tailscale.changes.lock().expect("changes").clear();
        tailscale.fails(false);
        tailscale.silent(false);
        (dir, owned, tailscale)
    }

    #[tokio::test]
    async fn an_entry_nobody_saw_added_is_never_removed() {
        // Someone made the very same one since.
        let (_dir, owned, tailscale) = unsure().await;
        tailscale.holds(ours());
        owned.turn_off(&tailscale).await.expect("left");
        assert_eq!((tailscale.changes(), tailscale.held()), (0, ours()));
        assert!(owned.is_empty());

        // Turned on again in between, it is used, and still not ours.
        let (_dir, owned, tailscale) = unsure().await;
        tailscale.holds(ours());
        owned.turn_on(&entry(), &tailscale).await.expect("used");
        owned.turn_off(&tailscale).await.expect("left");
        assert_eq!((tailscale.changes(), tailscale.held()), (0, ours()));
    }

    #[tokio::test]
    async fn an_entry_that_was_not_added_after_all_is_added_again() {
        let (_dir, owned, tailscale) = unsure().await;
        owned.turn_on(&entry(), &tailscale).await.expect("added");
        assert_eq!(owned.read(), Some(ours_of(entry())));
        owned.turn_off(&tailscale).await.expect("removed");
        assert_eq!((tailscale.changes(), tailscale.held()), (2, json!({})));
    }

    #[tokio::test]
    async fn a_record_that_does_not_say_who_added_the_entry_removes_nothing() {
        let (_dir, owned) = owned();
        let old = serde_json::to_vec(&entry()).expect("json");
        private_file::write(&owned.0, &old).expect("written");
        let tailscale = Fake::holding(ours());
        owned.turn_off(&tailscale).await.expect("left");
        assert_eq!((tailscale.changes(), tailscale.held()), (0, ours()));
    }

    #[tokio::test]
    async fn an_entry_added_before_a_restart_is_removed_after_it() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(json!({}));
        owned.turn_on(&entry(), &tailscale).await.expect("added");
        assert_eq!(*tailscale.served.lock().expect("served"), ours());
        let after = Owned::at(owned.0.clone());
        assert_eq!(after.read(), Some(ours_of(entry())));
        after.turn_off(&tailscale).await.expect("removed");
        assert_eq!(*tailscale.served.lock().expect("served"), json!({}));
        assert_eq!(after.read(), None);
    }

    #[tokio::test]
    async fn an_entry_the_person_made_is_used_and_never_removed() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(ours());
        owned.turn_on(&entry(), &tailscale).await.expect("used");
        assert_eq!(owned.read(), None);
        owned.turn_off(&tailscale).await.expect("nothing to do");
        assert_eq!(tailscale.changes(), 0);
        assert_eq!(*tailscale.served.lock().expect("served"), ours());
    }

    #[tokio::test]
    async fn an_entry_changed_since_is_left_and_no_longer_ours() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(json!({}));
        owned.turn_on(&entry(), &tailscale).await.expect("added");
        let theirs = served(NAME, "http://127.0.0.1:3000");
        *tailscale.served.lock().expect("served") = theirs.clone();
        owned.turn_off(&tailscale).await.expect("left");
        assert_eq!(*tailscale.served.lock().expect("served"), theirs);
        assert_eq!((tailscale.changes(), owned.read()), (1, None));
        // Even if it becomes what HoneyPot would have set.
        *tailscale.served.lock().expect("served") = ours();
        owned.turn_off(&tailscale).await.expect("left");
        assert_eq!(tailscale.changes(), 1);
    }

    #[tokio::test]
    async fn a_removal_that_failed_is_remembered() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(json!({}));
        owned.turn_on(&entry(), &tailscale).await.expect("added");
        tailscale.fails(true);
        assert!(owned.turn_off(&tailscale).await.is_err());
        assert_eq!(owned.read(), Some(ours_of(entry())));
        tailscale.fails(false);
        owned.turn_off(&tailscale).await.expect("removed");
        assert_eq!(owned.read(), None);
    }

    #[tokio::test]
    async fn an_entry_that_was_not_added_is_not_ours() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(json!({}));
        tailscale.fails(true);
        assert!(owned.turn_on(&entry(), &tailscale).await.is_err());
        assert_eq!(owned.read(), None);
    }

    #[tokio::test]
    async fn the_former_entry_goes_before_another_one_comes() {
        let (_dir, owned) = owned();
        let tailscale = Fake::holding(json!({}));
        owned.turn_on(&entry(), &tailscale).await.expect("added");
        let moved = Entry {
            port: 7500,
            ..entry()
        };
        owned.turn_on(&moved, &tailscale).await.expect("moved");
        let changes = tailscale.changes.lock().expect("changes").clone();
        assert_eq!(changes[1], "serve --https=7443 off");
        assert_eq!((changes.len(), owned.read()), (3, Some(ours_of(moved))));
    }
}
