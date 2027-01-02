//! The views a phone shows, kept up to date on its live connection. Each one is read through its
//! own route, as if the phone had asked for it: what it may see is decided in one place.
//!
//! One change of a view travels at a time. While the phone has not said that it has it, others add
//! up: a slow network gets the last state, not every step that led to it.

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::header::{ETAG, IF_NONE_MATCH};
use axum::http::{Request, StatusCode};
use honeypot_core::mobile::MobileDevice;
use serde::Deserialize;
use tower::ServiceExt as _;

use crate::answers::PATCH;
use crate::dto::LiveMessage;
use crate::guard::Lang;
use crate::routes::{self, Phone};

/// The views of one screen.
const MOST: usize = 8;
/// A longer change is read over HTTP, where it is squeezed and does not hold the other messages.
const LONGEST: usize = 24 * 1024;

/// A view, and the version of it that the phone holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Named {
    pub path: String,
    pub tag: String,
}

struct Shown {
    view: Named,
    /// The version sent, until the phone says what it has.
    travels: Option<String>,
    /// It changed meanwhile.
    again: bool,
}

pub(crate) struct Views {
    routes: Router,
    phone: Phone,
    device: MobileDevice,
    shown: Vec<Shown>,
}

impl Views {
    pub fn new(phone: &Phone, device: &MobileDevice) -> Self {
        Self {
            routes: routes::private(phone).with_state(phone.clone()),
            phone: phone.clone(),
            device: device.clone(),
            shown: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    /// What the phone shows now. `lately`: something changed since it may have read it.
    pub fn show(&mut self, views: Vec<Named>, lately: bool) {
        let views = views.into_iter().filter(|view| is_followed(&view.path));
        let shown = views.take(MOST).map(|view| Shown {
            // What is new here may be as old as it likes: read over a slow network, or before
            // the phone was away.
            again: lately || !self.shown.iter().any(|known| known.view == view),
            travels: None,
            view,
        });
        self.shown = shown.collect();
    }

    /// Something has to be looked at again, and nothing of it travels.
    pub fn wait(&self) -> bool {
        let waits = |shown: &Shown| shown.again && shown.travels.is_none();
        self.shown.iter().any(waits)
    }

    pub fn show_a_conversation(&self) -> bool {
        self.shown.iter().any(|shown| is_talk(&shown.view.path))
    }

    pub fn show_only_a_chat(&self) -> bool {
        let chat = |shown: &Shown| shown.view.path.starts_with("/api/chats/");
        !self.is_empty() && self.shown.iter().all(chat)
    }

    /// The phone has this version: the one sent, or another when it read the view meanwhile.
    pub fn got(&mut self, got: Named) {
        if let Some(shown) = self.shown.iter_mut().find(|s| s.view.path == got.path) {
            shown.again |= shown.travels.take().is_some_and(|sent| sent != got.tag);
            shown.view = got;
        }
    }

    /// Something changed: what to tell of each view. `typed`: only the conversations, and those
    /// that wait to be looked at again.
    pub async fn changed(&mut self, typed: bool) -> Vec<LiveMessage> {
        let mut messages = Vec::new();
        for at in 0..self.shown.len() {
            let shown = &mut self.shown[at];
            if typed && !shown.again && !is_talk(&shown.view.path) {
                continue;
            }
            if shown.travels.is_some() {
                shown.again = true;
                continue;
            }
            shown.again = false;
            let view = shown.view.clone();
            let (sent, message) = match self.read(&view).await {
                Read::Same => continue,
                Read::Patch { tag, patch } => (
                    tag.clone(),
                    LiveMessage::View {
                        path: view.path,
                        base: view.tag,
                        tag,
                        patch,
                    },
                ),
                // The phone reads it, then names what it holds.
                Read::Whole => (String::new(), LiveMessage::Stale { path: view.path }),
            };
            self.shown[at].travels = Some(sent);
            messages.push(message);
        }
        // Working them out took time.
        if !self.phone.gateway.0.devices.contains(&self.device.id) {
            messages.clear();
        }
        messages
    }

    async fn read(&self, view: &Named) -> Read {
        let request = Request::get(&view.path)
            .header(IF_NONE_MATCH, &view.tag)
            .header(PATCH, "1")
            .body(Body::empty());
        let Ok(mut request) = request else {
            return Read::Whole;
        };
        let lang = Lang::of(request.uri());
        request.extensions_mut().insert(lang);
        request.extensions_mut().insert(self.device.clone());
        let Ok(response) = self.routes.clone().oneshot(request).await;
        if response.status() == StatusCode::NOT_MODIFIED {
            return Read::Same;
        }
        let tag = response.headers().get(ETAG).and_then(|t| t.to_str().ok());
        let (Some(tag), true) = (
            tag.map(str::to_owned),
            response.status() == StatusCode::OK && response.headers().contains_key(PATCH),
        ) else {
            return Read::Whole;
        };
        let body = to_bytes(response.into_body(), LONGEST).await.ok();
        match body.and_then(|body| serde_json::from_slice(&body).ok()) {
            Some(patch) => Read::Patch { tag, patch },
            None => Read::Whole,
        }
    }
}

enum Read {
    Same,
    Patch {
        tag: String,
        patch: serde_json::Value,
    },
    Whole,
}

/// The closed list of what is followed: the screens that change while somebody looks at them.
fn is_followed(path: &str) -> bool {
    let path = path.split('?').next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').skip(1).collect();
    matches!(
        parts[..],
        ["api", "board"]
            | ["api", "requests" | "tasks" | "chats", _]
            | ["api", "tasks", _, "thread"]
            | ["api", "tasks", _, "agents", _, _]
    )
}

/// The page of an agent or of a chat, where its words are read while it writes them.
fn is_talk(path: &str) -> bool {
    path.starts_with("/api/chats/") || path.contains("/agents/")
}

#[test]
fn only_the_screens_that_live_are_followed() {
    for path in [
        "/api/board?lang=fr",
        "/api/board?project=p&lang=fr",
        "/api/tasks/t1?lang=en",
        "/api/tasks/t1/thread?lang=en",
        "/api/tasks/t1/agents/x1/dev-1?full=true&lang=fr",
        "/api/chats/c1?count=100&lang=fr",
        "/api/requests/r1?lang=fr",
    ] {
        assert!(is_followed(path), "{path}");
    }
    for path in [
        "",
        "/",
        "/api/events",
        "/api/session",
        "/api/tasks/t1/diff",
        "/api/tasks/t1/agents/x1/dev-1/engine",
        "/api/images/task/t1/a.png",
        "https://elsewhere/api/board",
        "/api/projects/p/pulls",
    ] {
        assert!(!is_followed(path), "{path}");
    }
}
