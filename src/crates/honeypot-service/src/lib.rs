//! HoneyPot central service (spec §3).
//!
//! Separate process: tasks keep running when the desktop app is closed.
//! The desktop app and the mobile web app are only clients of this API.
//!
//! Security (§12): authentication is mandatory, even on `localhost`.
//! The token lives in the app's data folder (`api-token`).

pub mod auth;

use std::sync::Arc;

use axum::{Json, Router, middleware, routing::get};
use honeypot_store::DataLayout;
use serde_json::json;

/// State shared by all requests.
#[derive(Clone)]
pub struct AppState {
    pub layout: Arc<DataLayout>,
    pub api_token: Arc<str>,
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/info", get(info))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_token,
        ));

    Router::new()
        .route("/health", get(health))
        .nest("/api/v1", api)
        .with_state(state)
}

async fn health() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

async fn info(
    axum::extract::State(state): axum::extract::State<AppState>,
) -> Json<serde_json::Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": state.layout.root(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use tower::ServiceExt;

    fn app() -> Router {
        router(AppState {
            layout: Arc::new(DataLayout::new("/tmp/honeypot-test")),
            api_token: Arc::from("secret"),
        })
    }

    #[tokio::test]
    async fn health_is_public() {
        let res = app()
            .oneshot(Request::get("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn api_requires_token() {
        let res = app()
            .oneshot(Request::get("/api/v1/info").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let res = app()
            .oneshot(
                Request::get("/api/v1/info")
                    .header(header::AUTHORIZATION, "Bearer secret")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
