//! The tools of a run that only reads (spec §8, "A review by an agent"): it gives its opinion,
//! and nothing else. It neither writes in the task nor reads what the other agents said there.

use super::{TOOL_NAMES, ToolError, ToolRequest};

const LEFT: [&str; 3] = ["request_permission", "report_progress", "submit_verdict"];

/// What it is not shown.
pub(crate) fn hidden() -> Vec<String> {
    TOOL_NAMES
        .iter()
        .filter(|name| !LEFT.contains(name))
        .map(|name| (*name).to_owned())
        .collect()
}

/// A tool it was not shown may be called all the same.
pub(super) fn check(request: &ToolRequest) -> Result<(), ToolError> {
    match request {
        ToolRequest::RequestPermission { .. }
        | ToolRequest::ReportProgress { .. }
        | ToolRequest::SubmitVerdict { .. } => Ok(()),
        _ => Err(ToolError::forbidden(
            "you only read here: give your opinion with `submit_verdict`",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_opinion_is_left() {
        let hidden = hidden();
        assert_eq!(hidden.len(), TOOL_NAMES.len() - LEFT.len());
        assert!(hidden.iter().any(|t| t == "write_artifact"));
        assert!(check(&ToolRequest::ReadMessages).is_err());
        let notes = ToolRequest::ReadNotes {
            topic: None,
            scope: Default::default(),
        };
        assert!(check(&notes).is_err());
    }
}
