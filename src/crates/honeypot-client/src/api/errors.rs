//! The error of a non-2xx answer.

use super::*;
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
}

/// Error of a non-2xx answer: `{"error": {"code", "message"}}`, 401 without a body.
pub fn error_from(status: u16, body: &str) -> ClientError {
    if status == 401 {
        return ClientError::Unauthorized;
    }
    match serde_json::from_str::<ApiErrorBody>(body) {
        Ok(parsed) => ClientError::Api {
            code: parsed.error.code,
            message: parsed.error.message,
        },
        Err(_) => ClientError::BadResponse(format!("HTTP {status}")),
    }
}
