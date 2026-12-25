//! Caller identity and the session-token registry.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

/// What kind of agent is calling the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A worker agent executing a step.
    Agent,
    /// The supervisor of a supervised step.
    Supervisor,
    /// The conversational agent (chat) attached to a project.
    Chat,
    /// The concierge (spec §17): a short read-only session that writes the daily digest. It
    /// only sees the concierge tools ([`crate::CONCIERGE_TOOLS`]).
    Concierge,
    /// The concierge of one task: a short session that answers the human and the questions
    /// of the agents. It only sees [`crate::TASK_CONCIERGE_TOOLS`].
    TaskConcierge,
}

/// Who is behind a session token. Identifiers are opaque strings owned by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CallerIdentity {
    pub project: String,
    pub execution: String,
    /// Task the session works for; `None` for chats and the daily digest.
    pub task: Option<String>,
    /// `None` for chat sessions that are not tied to a step.
    pub step: Option<String>,
    pub agent: String,
    pub role: Role,
    /// Tools, or arguments of a tool (`tool.argument`), that are of no use to this session: not
    /// listed, for as long as it lives. This is
    /// not a right: a call is decided by the role, then by the backend.
    #[serde(default)]
    pub hidden: Vec<String>,
}

/// A secret bearer token identifying one agent session. `Debug` never prints the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(String);

impl SessionToken {
    /// Generates a fresh 256-bit random token.
    pub fn generate() -> Self {
        // Two v4 UUIDs: 2 x 122 random bits from the OS CSPRNG.
        Self(format!(
            "hp_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        ))
    }

    /// The secret value, to hand to the agent (header or env var).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

/// Registry of live sessions, shared between the engine (register/revoke) and the server
/// (lookup). Cheap to clone.
#[derive(Debug, Clone, Default)]
pub struct SessionRegistry {
    inner: Arc<RwLock<HashMap<String, CallerIdentity>>>,
}

impl SessionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new session and returns its token.
    pub fn register(&self, identity: CallerIdentity) -> SessionToken {
        let token = SessionToken::generate();
        self.write().insert(token.0.clone(), identity);
        token
    }

    /// Revokes one token. Returns whether it existed.
    pub fn revoke(&self, token: &SessionToken) -> bool {
        self.write().remove(&token.0).is_some()
    }

    /// Revokes every session of an execution. Returns how many were removed.
    pub fn revoke_execution(&self, execution: &str) -> usize {
        let mut map = self.write();
        let before = map.len();
        map.retain(|_, id| id.execution != execution);
        before - map.len()
    }

    pub fn len(&self) -> usize {
        self.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Resolves a presented token. Compares against every entry in constant time per entry,
    /// so response time does not leak which prefix matched.
    pub fn resolve(&self, presented: &str) -> Option<CallerIdentity> {
        let map = self.read();
        let mut found = None;
        for (token, identity) in map.iter() {
            if bool::from(token.as_bytes().ct_eq(presented.as_bytes())) {
                found = Some(identity.clone());
            }
        }
        found
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, HashMap<String, CallerIdentity>> {
        self.inner.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, HashMap<String, CallerIdentity>> {
        self.inner.write().unwrap_or_else(|e| e.into_inner())
    }
}
