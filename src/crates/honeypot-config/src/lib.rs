//! HoneyPot configuration, read from the **root folder** (spec §4).
//!
//! ```text
//! <root>/
//!   agents/*.yaml
//!   orchestrations/*.yaml
//!   skills/<name>/SKILL.md
//!   projects/<project>/project.yaml (+ local agents/, orchestrations/, skills/)
//! ```
//!
//! - [`model`]: the Rust types of the YAML files (also used to generate the JSON schemas).
//! - [`loader`]: reads the root folder, with the "project overrides root" rule.
//! - [`resolve`]: freezes an orchestration for an execution (sub-orchestrations, overrides, learned permissions).
//! - [`validate`]: the checks of `honeypot validate` (§7).
//! - [`schema`]: the JSON schemas published for editor autocompletion.
//! - [`writer`]: writes the root folder from the app (atomic, validated, hash-checked).
//! - [`usage`]: what refers to an agent or orchestration ("used by").
//! - [`launch_plan`]: the steps of a resolved orchestration, and where it can end early.
//! - [`templates`]: starting points for new agents and orchestrations.

pub mod effort;
pub mod launch_plan;
pub mod loader;
pub mod model;
pub mod resolve;
pub mod review_run;
pub mod scaffold;
pub mod schema;
pub mod serde_text;
pub mod templates;
pub mod usage;
pub mod validate;
pub mod writer;

pub use loader::{Catalog, ConfigFile, Diagnostic, Severity, Skill, load_root};
pub use model::{AgentDef, Orchestration, ProjectConfig, Step};
pub use resolve::{
    ResolveError, ResolveOptions, ResolvedOrchestration, SINGLE_AGENT_PREFIX, resolve,
    resolve_agent, resolve_with, single_agent,
};
pub use scaffold::{Engine, ScaffoldError, Team, scaffold_root, scaffold_root_for};
