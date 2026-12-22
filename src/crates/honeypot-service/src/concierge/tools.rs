//! The notebook, `post_note`, and the MCP tool host of the concierge.

use crate::core::Core;
use crate::task_concierge;
use async_trait::async_trait;
use honeypot_core::concierge::{ConciergeEvent, covers_since};
use honeypot_engine::{ConciergeHost, ConciergeToolError};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Weak};

use super::{
    DIGEST_MAX_BYTES, NOTEBOOK_MAX_BYTES, changed, overview, read_artifact, read_log_excerpt,
    task_digest,
};

fn notebook_read(core: &Core) -> Value {
    let text = std::fs::read_to_string(core.layout.concierge_notebook()).unwrap_or_default();
    json!({ "content": text })
}

pub(crate) fn write_notebook(path: &Path, content: &str) -> Result<Value, ConciergeToolError> {
    if content.len() > NOTEBOOK_MAX_BYTES {
        return Err(ConciergeToolError::Invalid(format!(
            "the notebook is limited to {NOTEBOOK_MAX_BYTES} bytes ({} given): keep it short",
            content.len()
        )));
    }
    let tmp = path.with_extension("md.tmp");
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&tmp, content)?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| ConciergeToolError::Failed(format!("cannot write the notebook: {e}")))?;
    Ok(json!({ "ok": true, "size": content.len() }))
}

fn post_note(core: &Core, wake: &str, kind: &str, text: &str) -> Result<Value, ConciergeToolError> {
    if kind != "digest" {
        return Err(ConciergeToolError::Invalid(format!(
            "unknown note kind {kind:?}: only \"digest\""
        )));
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(ConciergeToolError::Invalid(
            "the digest is empty".to_owned(),
        ));
    }
    if text.len() > DIGEST_MAX_BYTES {
        return Err(ConciergeToolError::Invalid(format!(
            "the digest is limited to {DIGEST_MAX_BYTES} bytes ({} given): make it shorter",
            text.len()
        )));
    }
    let live = core
        .concierge
        .live()
        .filter(|l| l.wake == wake)
        .ok_or_else(|| ConciergeToolError::Invalid("this wake-up is over".to_owned()))?;
    let now = core.now();
    let event = ConciergeEvent::DigestPublished {
        wake: wake.to_owned(),
        text: text.to_owned(),
        covers_since: live.covers_since,
        published_at: now,
        harness: live.harness,
        model: live.model,
    };
    core.concierge
        .append(event, now)
        .map_err(|e| ConciergeToolError::Failed(e.to_string()))?;
    changed(core);
    Ok(json!({ "ok": true }))
}

// ---------------------------------------------------------------------------
// Tool host
// ---------------------------------------------------------------------------

pub(super) struct Host {
    core: Weak<Core>,
}

/// Injects the concierge tools into the engine (at startup).
pub fn install(core: &Arc<Core>) {
    core.engine.set_concierge_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, ConciergeToolError> {
    args[name]
        .as_str()
        .ok_or_else(|| ConciergeToolError::Invalid(format!("{name} is required")))
}

#[async_trait]
impl ConciergeHost for Host {
    async fn tool(&self, wake: &str, name: &str, args: Value) -> Result<Value, ConciergeToolError> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| ConciergeToolError::Failed("the service is stopping".to_owned()))?;
        let wake = wake.to_owned();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || {
            let core = core.as_ref();
            if task_concierge::is_wake(&wake) {
                return task_concierge::tool(core, &wake, &name, &args);
            }
            match name.as_str() {
                "overview" => {
                    let since = core
                        .concierge
                        .live()
                        .filter(|l| l.wake == wake)
                        .map_or_else(|| covers_since(None, core.now()), |l| l.covers_since);
                    Ok(overview(core, since))
                }
                "task_digest" => task_digest(core, arg(&args, "project")?, arg(&args, "task")?),
                "read_artifact" => {
                    read_artifact(core, arg(&args, "execution")?, arg(&args, "name")?)
                }
                "read_log_excerpt" => {
                    let last_n = args["last_n"]
                        .as_u64()
                        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
                    read_log_excerpt(core, arg(&args, "execution")?, last_n)
                }
                "notebook_read" => Ok(notebook_read(core)),
                "notebook_write" => {
                    write_notebook(&core.layout.concierge_notebook(), arg(&args, "content")?)
                }
                "post_note" => post_note(core, &wake, arg(&args, "kind")?, arg(&args, "text")?),
                other => Err(ConciergeToolError::NotFound(format!("tool {other}"))),
            }
        })
        .await
        .map_err(|e| ConciergeToolError::Failed(e.to_string()))?
    }
}
