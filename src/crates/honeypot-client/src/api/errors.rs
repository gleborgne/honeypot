//! The error of a non-2xx answer.

use super::*;
use crate::cannot_finish::CannotFinish;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
struct ApiErrorBody {
    error: ApiErrorDetail,
}

#[derive(Debug, Clone, Deserialize)]
struct ApiErrorDetail {
    code: String,
    #[serde(default)]
    message: String,
    /// What comes with some codes.
    #[serde(flatten)]
    more: serde_json::Map<String, serde_json::Value>,
}

/// Error of a non-2xx answer: `{"error": {"code", "message"}}`, 401 without a body.
pub fn error_from(status: u16, body: &str) -> ClientError {
    if status == 401 {
        return ClientError::Unauthorized;
    }
    match serde_json::from_str::<ApiErrorBody>(body) {
        Ok(ApiErrorBody { error }) if error.code == "concierge_unavailable" => {
            let why = error.more.get("reason").and_then(|why| why.as_str());
            ClientError::ConciergeUnavailable(why.unwrap_or("other").to_owned())
        }
        Ok(ApiErrorBody { error }) => match CannotFinish::read(&error.code, error.more) {
            Some(refusal) => ClientError::CannotFinish(Box::new(refusal)),
            None => ClientError::Api {
                code: error.code,
                message: error.message,
            },
        },
        Err(_) => ClientError::BadResponse(format!("HTTP {status}")),
    }
}
