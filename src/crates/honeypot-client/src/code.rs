//! The code an agent of another machine starts from: what git says of the copies of each machine,
//! and sending the commits of this one to the online repository (the only way they travel).

use std::time::Duration;

use honeypot_core::code::{CodeAnswer, CodeHereQuestion, CodePush, CodeQuestion, ProjectOrigins};
use reqwest::Method;
use serde::Serialize;
use serde_json::json;

use super::cache::{CachedClient, Key, Value};
use super::http::HttpClient;
use super::{ClientError, ClientResult};

/// The service gives up a push after two minutes.
const PUSH_TIMEOUT: Duration = Duration::from_secs(150);

pub trait CodeClient {
    /// The copies a launch would work in, on the machine of the agent. `NotFound`: its service is
    /// older than the question.
    fn code(&self, question: &CodeQuestion) -> ClientResult<CodeAnswer> {
        let _ = question;
        Err(ClientError::NotFound("code".into()))
    }
    /// The copies this machine has of the same online repositories.
    fn code_here(&self, question: &CodeHereQuestion) -> ClientResult<CodeAnswer> {
        let _ = question;
        Err(ClientError::NotFound("code".into()))
    }
    /// Asks the online repositories again: the human changed something about them. Waits.
    fn code_again(&self, question: &CodeQuestion) -> ClientResult<()> {
        let question = CodeQuestion {
            again: true,
            ..question.clone()
        };
        self.code(&question).map(|_| ())
    }
    /// Puts online what the human was shown of a branch, nothing newer. Waits.
    fn push_code(&self, push: &CodePush) -> ClientResult<()> {
        let _ = push;
        Err(ClientError::NotFound("code".into()))
    }
    /// The online repositories each project works on.
    fn origins(&self) -> ClientResult<Vec<ProjectOrigins>> {
        Err(ClientError::NotFound("origins".into()))
    }
}

/// A route the service does not have answers without a body of ours.
fn known<T>(answer: ClientResult<T>) -> ClientResult<T> {
    answer.map_err(|error| match error {
        ClientError::BadResponse(why) if why == "HTTP 404" => ClientError::NotFound("code".into()),
        error => error,
    })
}

impl HttpClient {
    fn ask_code<T: Serialize>(&self, path: &str, question: &T) -> ClientResult<CodeAnswer> {
        known(self.post(path, &json!(question)))
    }
}

impl CodeClient for HttpClient {
    fn code(&self, question: &CodeQuestion) -> ClientResult<CodeAnswer> {
        self.ask_code("/code", question)
    }

    fn code_here(&self, question: &CodeHereQuestion) -> ClientResult<CodeAnswer> {
        self.ask_code("/code/here", question)
    }

    fn push_code(&self, push: &CodePush) -> ClientResult<()> {
        self.send_within(Method::POST, "/code/push", Some(&json!(push)), PUSH_TIMEOUT)
            .map(|_| ())
    }

    fn origins(&self) -> ClientResult<Vec<ProjectOrigins>> {
        known(self.get("/origins"))
    }
}

impl CodeClient for CachedClient {
    fn code(&self, question: &CodeQuestion) -> ClientResult<CodeAnswer> {
        self.read(Key::Code(question.clone()), |v| match v {
            Value::Code(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn code_here(&self, question: &CodeHereQuestion) -> ClientResult<CodeAnswer> {
        self.read(Key::CodeHere(question.clone()), |v| match v {
            Value::Code(x) => Some(x.clone()),
            _ => None,
        })
    }

    fn code_again(&self, question: &CodeQuestion) -> ClientResult<()> {
        self.wrote(self.inner().code_again(question))
    }

    fn push_code(&self, push: &CodePush) -> ClientResult<()> {
        self.wrote(self.inner().push_code(push))
    }

    fn origins(&self) -> ClientResult<Vec<ProjectOrigins>> {
        self.read(Key::Origins, |v| match v {
            Value::Origins(x) => Some(x.clone()),
            _ => None,
        })
    }
}
