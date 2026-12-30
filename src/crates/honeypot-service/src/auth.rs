//! Access token and origin checks for the local API (spec §12).

use std::fs;
use std::io;
use std::path::Path;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use honeypot_mobile::private_file;

use crate::AppState;
use crate::error::ApiError;

/// Reads the existing token, or creates a new one (random, 2 × UUID v4). One that another account
/// of the machine could have written is not used: whoever wrote it would know it.
pub fn load_or_create_token(path: &Path) -> io::Result<String> {
    if let Some(bytes) = private_file::read(path)? {
        let token = String::from_utf8(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !token.trim().is_empty() {
            return Ok(token.trim().to_owned());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    private_file::replace(path, token.as_bytes())?;
    Ok(token)
}

/// Middleware: requires `Authorization: Bearer <token>`.
///
/// WebSocket upgrades (browsers cannot set headers) may pass `?token=<token>` instead.
pub async fn require_token(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let is_upgrade = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));

    let from_header = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let from_query = if is_upgrade {
        request.uri().query().and_then(query_token)
    } else {
        None
    };

    let known = |token: &str| {
        let is = |known: &str| constant_time_eq(token.as_bytes(), known.as_bytes());
        is(&state.api_token) | is(&state.gateway_token)
    };
    match from_header.or(from_query) {
        Some(token) if known(token) => {
            const MACHINE: &str = "x-honeypot-machine";
            let expected = request.headers().get(MACHINE);
            if let Some(expected) = expected {
                if expected.as_bytes() != state.machine.id.as_str().as_bytes() {
                    return Err(StatusCode::CONFLICT);
                }
                let identity = expected.clone();
                let mut response = next.run(request).await;
                response.headers_mut().insert(MACHINE, identity);
                Ok(response)
            } else {
                Ok(next.run(request).await)
            }
        }
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

fn query_token(query: &str) -> Option<&str> {
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
}

/// Constant-time comparison: does not reveal the position of the first wrong character.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Strict `Origin` check for WebSockets (CSRF and DNS rebinding from a browser).
/// Clients that are not browsers send no `Origin`: they pass (the token still applies).
pub fn check_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return Ok(());
    };
    let host = origin
        .to_str()
        .ok()
        .and_then(|o| o.split_once("://"))
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default())
        .map(|authority| {
            // Strip the port; keep IPv6 brackets.
            match authority.rfind(':') {
                Some(i) if !authority.ends_with(']') => &authority[..i],
                _ => authority,
            }
        });
    match host {
        Some("localhost" | "127.0.0.1" | "[::1]") => Ok(()),
        _ => Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "forbidden_origin",
            "the Origin header is not a local address",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the start of the service leaves it, whatever the umask.
    fn data_folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        private_file::claim(dir.path(), private_file::Others::MayRead).unwrap();
        dir
    }

    #[test]
    fn token_is_created_once_then_reused() {
        let dir = data_folder();
        let path = dir.path().join("api-token");
        let first = load_or_create_token(&path).unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(load_or_create_token(&path).unwrap(), first);
    }

    #[cfg(unix)]
    #[test]
    fn a_token_others_could_write_is_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let dir = data_folder();
        let path = dir.path().join("api-token");
        fs::write(&path, "known by someone else").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o664)).unwrap();
        let token = load_or_create_token(&path).unwrap();
        assert_eq!(token.len(), 64);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(load_or_create_token(&path).unwrap(), token);
    }

    #[test]
    fn origin_must_be_local() {
        let with = |origin: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::ORIGIN, origin.parse().unwrap());
            check_origin(&h)
        };
        assert!(check_origin(&HeaderMap::new()).is_ok());
        assert!(with("http://localhost:7420").is_ok());
        assert!(with("http://127.0.0.1:3000").is_ok());
        assert!(with("https://evil.example").is_err());
        assert!(with("http://localhost.evil.example").is_err());
    }

    #[test]
    fn token_is_read_from_the_query() {
        assert_eq!(query_token("a=1&token=abc"), Some("abc"));
        assert_eq!(query_token("a=1"), None);
    }
}
