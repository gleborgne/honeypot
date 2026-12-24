//! Typed identifiers.
//!
//! Each identifier is a string wrapped in its own type: a `TaskId` cannot be
//! passed where an `ExecutionId` is expected.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! string_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    };
}

/// Adds `new()`: a UUID v7, sortable by creation time.
macro_rules! generated_id {
    ($name:ident) => {
        impl $name {
            pub fn new() -> Self {
                Self(uuid::Uuid::now_v7().to_string())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
    };
}

string_id!(
    /// Project identifier: the name of its home folder (`projects/<id>/`).
    ProjectId
);
string_id!(
    /// Identifier of a group of projects.
    GroupId
);
string_id!(
    /// Task identifier.
    TaskId
);
string_id!(
    /// Execution identifier (a run of an orchestration on a task).
    ExecutionId
);
string_id!(
    /// Free-form chat identifier.
    ChatId
);
string_id!(
    /// Step identifier, as written in the YAML (`id: spec`).
    StepId
);
string_id!(
    /// Identifier of a pending human request (question, review gate, permission…).
    RequestId
);
string_id!(
    /// Identifier of a paired mobile device.
    DeviceId
);

string_id!(
    /// Identifier of a machine that runs a service: made once, kept in its data folder.
    MachineId
);

generated_id!(GroupId);
generated_id!(TaskId);
generated_id!(ExecutionId);
generated_id!(ChatId);
generated_id!(RequestId);
generated_id!(DeviceId);
generated_id!(MachineId);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_ids_are_unique_and_sortable() {
        let a = TaskId::new();
        let b = TaskId::new();
        assert_ne!(a, b);
        assert!(a < b, "UUID v7: ordering follows creation time");
    }

    #[test]
    fn ids_serialize_as_plain_strings() {
        let id = ProjectId::from("my-project");
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"my-project\"");
    }
}
