//! The files of the page, built by `npm run build` in `src/mobile-web` and held in the program. A
//! debug build reads them from the disk at each request.

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::refusal::Refusal;

#[derive(RustEmbed)]
#[folder = "../../mobile-web/dist/"]
#[allow_missing = true]
struct Files;

const INDEX: &str = "index.html";
/// Their name holds a hash of their content.
const FOREVER: &str = "public, max-age=31536000, immutable";

const NOT_BUILT: &str = "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\">\
    <meta name=\"viewport\" content=\"width=device-width\"><title>HoneyPot</title>\
    <p>This version of HoneyPot was built without its phone page.\
    <p lang=\"fr\">Cette version de HoneyPot a été construite sans sa page pour téléphone.</html>";

/// Does this build hold the page?
pub fn is_built() -> bool {
    Files::get(INDEX).is_some()
}

/// Everything that is not a route of the API.
pub(crate) async fn serve(method: Method, uri: Uri) -> Response {
    if !matches!(method, Method::GET | Method::HEAD) || uri.path().starts_with("/api/") {
        return Refusal::not_found().into_response();
    }
    if uri.path() == "/" && !is_built() {
        let html = (CONTENT_TYPE, "text/html; charset=utf-8");
        return (StatusCode::SERVICE_UNAVAILABLE, [html], NOT_BUILT).into_response();
    }
    let Some((name, file)) = name_of(uri.path()).and_then(|name| Some((name, Files::get(name)?)))
    else {
        return Refusal::not_found().into_response();
    };
    let cache = if name.starts_with("assets/") {
        FOREVER
    } else {
        "no-cache"
    };
    let headers = [(CONTENT_TYPE, kind_of(name)), (CACHE_CONTROL, cache)];
    (headers, file.data.into_owned()).into_response()
}

/// The file an address names. The names of the build are plain: nothing is decoded, and whatever
/// could climb out of the folder names nothing.
fn name_of(path: &str) -> Option<&str> {
    if path == "/" {
        return Some(INDEX);
    }
    let name = path.strip_prefix('/')?;
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let ok = |part: &str| !part.is_empty() && !part.starts_with('.') && part.chars().all(plain);
    name.split('/').all(ok).then_some(name)
}

fn kind_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_never_leaves_the_folder() {
        assert_eq!(name_of("/"), Some("index.html"));
        assert_eq!(name_of("/sw.js"), Some("sw.js"));
        assert_eq!(
            name_of("/assets/index-B1x_.js"),
            Some("assets/index-B1x_.js")
        );
        for path in [
            "/../Cargo.toml",
            "/assets/../../x",
            "/assets/%2e%2e/x",
            "/assets\\..\\x",
            "/C:/Windows/win.ini",
            "//server/share",
            "/assets//x",
            "/.env",
            "/assets/",
            "x",
        ] {
            assert_eq!(name_of(path), None, "{path}");
        }
    }

    #[test]
    fn the_browser_is_told_what_each_file_is() {
        assert_eq!(kind_of("sw.js"), "text/javascript; charset=utf-8");
        assert_eq!(kind_of("manifest.webmanifest"), "application/manifest+json");
        assert_eq!(kind_of("a.exe"), "application/octet-stream");
    }
}
