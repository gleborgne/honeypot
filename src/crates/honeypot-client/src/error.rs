//! Why a client call failed, with the translated text of the error banner.

use std::fmt;

use crate::cannot_finish::CannotFinish;

/// Why a client call failed. [`fmt::Display`] gives the translated text of the error banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The service cannot be reached.
    Unavailable(String),
    /// The service refused the token.
    Unauthorized,
    /// The service answered with an error: its stable `code` and English `message`.
    Api {
        code: String,
        message: String,
    },
    /// The service started nothing: a step of the recipe could never succeed.
    CannotFinish(Box<CannotFinish>),
    /// The concierge writes nothing now, with the reason (`off`, `budget`, `quota`…).
    ConciergeUnavailable(String),
    /// The answer could not be read.
    BadResponse(String),
    NotFound(String),
    /// Not in the cache yet: a background fetch is on its way (nothing to show to the user).
    Loading,
    /// A date and time typed by the user could not be read (the text as typed).
    BadDate(String),
    /// The commits of this computer could not be put online: nothing was started.
    NotSent(Box<ClientError>),
}

impl ClientError {
    /// The service said no: nothing was written. `false` when it is not known whether it was,
    /// because the answer was lost or the service failed on the way.
    pub fn is_refusal(&self) -> bool {
        match self {
            Self::Api { code, .. } => code != "internal",
            Self::Unauthorized
            | Self::CannotFinish(_)
            | Self::ConciergeUnavailable(_)
            | Self::NotFound(_)
            | Self::BadDate(_)
            | Self::NotSent(_) => true,
            Self::Unavailable(_) | Self::BadResponse(_) | Self::Loading => false,
        }
    }

    /// What the service said, as it said it: the text shown leaves it out.
    pub fn detail(&self) -> Option<String> {
        match self {
            Self::Api { code, message } => Some(format!("{code}: {message}")),
            Self::NotSent(why) => why.detail(),
            _ => None,
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tr = honeypot_i18n::translate;
        let text = match self {
            Self::Unavailable(why) => tr("ui.error.unavailable", &[("detail", why.clone())]),
            Self::Unauthorized => tr("ui.error.unauthorized", &[]),
            Self::Api { code, .. } if code == "internal" => tr("ui.error.internal", &[]),
            // What `gh` or `az` said tells what to do ("run gh auth login").
            Self::Api { code, message } if code == "ticket_site_failed" => {
                tr("ui.tickets.site_failed", &[("detail", message.clone())])
            }
            Self::Api { code, .. } => {
                // The service's codes are translated in the `api.error.*` catalogue.
                let key = format!("api.error.{code}");
                let known = tr(&key, &[]);
                if known == key {
                    // A code this app does not know (a newer service): a translated sentence
                    // with the code; the English message is for the logs.
                    tr("ui.error.api_unknown", &[("code", code.clone())])
                } else {
                    tr("ui.error.api", &[("detail", known)])
                }
            }
            Self::CannotFinish(refusal) => refusal.text(),
            Self::ConciergeUnavailable(why) => {
                let key = format!("ui.concierge.unavailable.{why}");
                let known = tr(&key, &[]);
                // A reason of a newer service.
                if known == key {
                    tr("ui.concierge.unavailable.other", &[])
                } else {
                    known
                }
            }
            Self::BadResponse(why) => tr("ui.error.bad_response", &[("detail", why.clone())]),
            Self::NotFound(what) => tr("ui.error.not_found", &[("what", what.clone())]),
            Self::Loading => tr("ui.error.loading", &[]),
            Self::BadDate(text) => tr("ui.error.bad_date", &[("value", text.clone())]),
            Self::NotSent(why) => tr("ui.machines.code.not_sent", &[("why", why.to_string())]),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for ClientError {}

pub type ClientResult<T> = Result<T, ClientError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_answer_is_not_a_refusal() {
        let api = |code: &str| ClientError::Api {
            code: code.into(),
            message: String::new(),
        };
        assert!(api("invalid_body").is_refusal());
        assert!(ClientError::NotFound("t-1".into()).is_refusal());
        assert!(ClientError::Unauthorized.is_refusal());
        assert!(!api("internal").is_refusal());
        assert!(!ClientError::Unavailable("timeout".into()).is_refusal());
        assert!(!ClientError::BadResponse("cut".into()).is_refusal());
    }
}
