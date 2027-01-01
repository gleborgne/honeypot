//! Why the gateway says no. A refusal travels to the outermost layer of the router as it is, and
//! becomes a sentence there, in the language of the phone.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use honeypot_client::ClientError;
use honeypot_i18n::{translate, use_locale_here};

use crate::caller::NOT_CONFIRMED;
use crate::dto::{AnsweredElsewhere, ErrorBody};
use crate::paths::without_folders;
use crate::pc::NOT_PAIRED;

#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub status: StatusCode,
    pub code: String,
    sentence: Sentence,
    pub answered: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Sentence {
    /// `mobile_gateway.error.<code>`.
    OfCode(Vec<(&'static str, String)>),
    Said(String),
}

pub type Answer<T> = Result<T, Refusal>;

impl Refusal {
    /// `code` has a text in `mobile_gateway.error`.
    pub fn new(status: StatusCode, code: &str) -> Self {
        Self {
            status,
            code: code.to_owned(),
            sentence: Sentence::OfCode(Vec::new()),
            answered: None,
        }
    }

    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        if let Sentence::OfCode(args) = &mut self.sentence {
            args.push((name, value.to_string()));
        }
        self
    }

    /// `sentence`: already in the language of the phone. Said where the folders of the PC are
    /// known, which is no longer so where the answer is written.
    pub fn said(status: StatusCode, code: &str, sentence: impl Into<String>) -> Self {
        Self {
            sentence: Sentence::Said(without_folders(&sentence.into())),
            ..Self::new(status, code)
        }
    }

    pub fn bad_request() -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request")
    }

    pub fn not_paired() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, NOT_PAIRED)
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found")
    }

    pub fn conflict(code: &str) -> Self {
        Self::new(StatusCode::CONFLICT, code)
    }

    pub fn too_large() -> Self {
        Self::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large")
    }

    pub fn service_down() -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "service_down")
    }

    pub fn already_answered(sentence: String) -> Self {
        Self {
            answered: Some(without_folders(&sentence)),
            ..Self::said(StatusCode::CONFLICT, "already_answered", sentence)
        }
    }

    /// The gateway itself failed. The cause goes to the log, never to the phone.
    pub fn internal(cause: &dyn std::fmt::Display) -> Self {
        tracing::error!(%cause, "the phone gateway failed");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal")
    }

    /// Not about what was asked: the phone or its door is no longer let in, or nobody knows
    /// whether it was done. A call that already did something else never tells it as a detail.
    pub fn breaks_the_call(&self) -> bool {
        [NOT_PAIRED, "service_down", NOT_CONFIRMED].contains(&self.code.as_str())
    }

    /// Why, in the language of the thread.
    pub fn text(&self) -> String {
        match &self.sentence {
            Sentence::OfCode(args) => {
                translate(&format!("mobile_gateway.error.{}", self.code), args)
            }
            Sentence::Said(text) => text.clone(),
        }
    }

    pub fn body(&self, lang: &str) -> ErrorBody {
        let _speak = use_locale_here(lang);
        ErrorBody {
            code: self.code.clone(),
            message: self.text(),
            answered: self
                .answered
                .clone()
                .map(|sentence| AnsweredElsewhere { sentence }),
        }
    }
}

/// What the service refuses because the screen is behind, each with its sentence for the phone.
const MOVED: [&str; 6] = [
    "nothing_open",
    "question_changed",
    "try_changed",
    "code_gone",
    "stale_points",
    "attachment_in_point",
];

/// The service refused with this code.
pub(crate) fn is_code(error: &ClientError, code: &str) -> bool {
    matches!(error, ClientError::Api { code: said, .. } if said == code)
}

/// What the local API refused. Worded on the thread of the call, which speaks the language of the
/// phone.
impl From<ClientError> for Refusal {
    fn from(error: ClientError) -> Self {
        match &error {
            // The token of the service changed under the gateway: for the phone, it is down.
            ClientError::Unavailable(_) | ClientError::Unauthorized | ClientError::Loading => {
                Self::service_down()
            }
            ClientError::NotFound(_) => Self::not_found(),
            ClientError::BadResponse(cause) => Self::internal(cause),
            ClientError::Api { code, .. } if code == "internal" => Self::internal(&error),
            ClientError::Api { code, .. } if code == NOT_PAIRED => Self::not_paired(),
            ClientError::Api { code, .. } if code == "approval_message_unsent" => {
                Self::conflict("approval_message_unsent")
            }
            // What was on the screen is no longer so: a whole sentence that says what to do.
            ClientError::Api { code, .. } if MOVED.contains(&code.as_str()) => Self::conflict(code),
            ClientError::Api { code, .. } => {
                let status = if code == "not_found" || code.starts_with("unknown_") {
                    StatusCode::NOT_FOUND
                } else {
                    StatusCode::CONFLICT
                };
                Self::said(status, code, error.to_string())
            }
            ClientError::CannotFinish(_) => {
                Self::said(StatusCode::CONFLICT, "cannot_finish", error.to_string())
            }
            ClientError::ConciergeUnavailable(_) => {
                let code = "concierge_unavailable";
                Self::said(StatusCode::CONFLICT, code, error.to_string())
            }
            ClientError::BadDate(_) => Self::bad_request(),
            ClientError::NotSent(_) => {
                Self::said(StatusCode::CONFLICT, "not_sent", error.to_string())
            }
        }
    }
}

impl IntoResponse for Refusal {
    /// The body is written by `guard::finish`, which knows the language.
    fn into_response(self) -> Response {
        let mut response = self.status.into_response();
        response.extensions_mut().insert(self);
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_speaks_the_language_of_the_phone() {
        let refusal = Refusal::not_paired();
        assert_ne!(refusal.body("fr").message, refusal.body("en").message);
        assert!(!refusal.body("fr").message.contains("mobile_gateway"));
    }

    #[test]
    fn what_moved_since_the_screen_was_read_is_said_in_a_whole_sentence() {
        for code in MOVED {
            let refusal: Refusal = ClientError::Api {
                code: code.into(),
                message: String::new(),
            }
            .into();
            for lang in ["fr", "en"] {
                let said = refusal.body(lang).message;
                assert!(said.ends_with('.') && !said.contains('_'), "{said}");
            }
        }
    }

    #[test]
    fn a_refusal_that_names_a_folder_loses_it_where_the_folders_are_known() {
        let pc =
            honeypot_client::mock::MockClient::new().with_folders(vec!["/srv/honeypot".into()]);
        let refusal = {
            let _pc = crate::paths::hide_here(std::sync::Arc::new(pc));
            let why = "/srv/honeypot/tasks/t1 is not a repository, see /home/v1/users";
            Refusal::said(StatusCode::CONFLICT, "cannot_start", why)
        };
        // Written on another thread.
        let message = refusal.body("en").message;
        assert!(message.contains("t1 is not"), "{message}");
        assert!(!message.contains("/srv"), "{message}");
        assert!(message.contains("/home/v1/users"), "{message}");
    }

    #[test]
    fn a_dead_service_is_never_a_path_or_a_token_problem() {
        for error in [
            ClientError::Unavailable("http://127.0.0.1:7420".into()),
            ClientError::Unauthorized,
        ] {
            let refusal = Refusal::from(error);
            assert_eq!(refusal.code, "service_down");
            assert_eq!(refusal.status, StatusCode::SERVICE_UNAVAILABLE);
            assert!(!refusal.body("en").message.contains("127.0.0.1"));
        }
    }

    #[test]
    fn the_codes_of_the_service_keep_their_meaning() {
        let api = |code: &str| {
            Refusal::from(ClientError::Api {
                code: code.into(),
                message: "x".into(),
            })
        };
        assert_eq!(api("unknown_task").status, StatusCode::NOT_FOUND);
        assert_eq!(api("code_changed").status, StatusCode::CONFLICT);
        assert_eq!(api("internal").code, "internal");
    }
}
