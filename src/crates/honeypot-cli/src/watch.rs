//! `honeypot watch`: follows an execution live on the WebSocket, with colors.

use std::io::{IsTerminal, Write};

use anyhow::anyhow;
use futures_util::StreamExt;
use honeypot_i18n::t;
use serde_json::Value;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::client::{Client, translate_or};

/// ANSI styling, disabled when the output is not a terminal or `NO_COLOR` is set.
#[derive(Clone, Copy)]
pub struct Style {
    on: bool,
}

impl Style {
    pub fn detect() -> Self {
        Self {
            on: std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    /// No colors at all (tests).
    #[cfg(test)]
    pub fn plain() -> Self {
        Self { on: false }
    }

    fn paint(self, code: &str, text: &str) -> String {
        if self.on {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }

    pub fn dim(self, text: &str) -> String {
        self.paint("2", text)
    }
    pub fn red(self, text: &str) -> String {
        self.paint("31", text)
    }
    pub fn green(self, text: &str) -> String {
        self.paint("32", text)
    }
    pub fn yellow(self, text: &str) -> String {
        self.paint("33", text)
    }
    pub fn cyan(self, text: &str) -> String {
        self.paint("36", text)
    }
    pub fn magenta_bold(self, text: &str) -> String {
        self.paint("1;35", text)
    }
    pub fn bold(self, text: &str) -> String {
        self.paint("1", text)
    }

    /// Color of an execution status.
    pub fn status(self, status: &str, text: &str) -> String {
        match status {
            "succeeded" => self.green(text),
            "failed" => self.red(text),
            "cancelled" | "interrupted" | "paused_quota" => self.yellow(text),
            "waiting_answer" | "waiting_review" => self.magenta_bold(text),
            _ => self.cyan(text),
        }
    }
}

fn is_final(status: &str) -> bool {
    matches!(status, "succeeded" | "failed" | "cancelled" | "interrupted")
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Renders the frames of one execution; remembers whether text was streamed.
struct Renderer {
    style: Style,
    /// The step whose deltas are on screen (its final message is then not repeated).
    streaming: Option<String>,
}

impl Renderer {
    fn end_stream(&mut self) {
        if self.streaming.take().is_some() {
            println!();
        }
    }

    /// Returns the final status when the execution is over.
    fn frame(&mut self, frame: &Value) -> Option<String> {
        let s = self.style;
        match str_of(frame, "type") {
            "delta" => {
                let step = str_of(frame, "step");
                if self.streaming.as_deref() != Some(step) {
                    self.end_stream();
                    println!(
                        "{}",
                        s.cyan(&t!(
                            "cli.watch.message",
                            agent = str_of(frame, "agent"),
                            step = step
                        ))
                    );
                    self.streaming = Some(step.to_owned());
                }
                print!("{}", s.dim(str_of(frame, "text")));
                let _ = std::io::stdout().flush();
            }
            "notification" => {
                self.end_stream();
                println!(
                    "{}",
                    s.yellow(&t!(
                        "cli.watch.notification",
                        step = str_of(frame, "step"),
                        message = str_of(frame, "message")
                    ))
                );
            }
            "lagged" => {
                self.end_stream();
                let skipped = frame.get("skipped").and_then(Value::as_u64).unwrap_or(0);
                println!("{}", s.yellow(&t!("cli.watch.lagged", skipped = skipped)));
            }
            "journal" => {
                let event = frame
                    .get("envelope")
                    .and_then(|e| e.get("event"))
                    .unwrap_or(&Value::Null);
                return self.event(event);
            }
            _ => {}
        }
        None
    }

    fn event(&mut self, event: &Value) -> Option<String> {
        let s = self.style;
        let kind = str_of(event, "type");
        if kind != "agent_message" {
            self.end_stream();
        }
        match kind {
            "step_state_changed" => {
                let state = str_of(event, "state");
                let line = t!(
                    "cli.watch.step",
                    step = str_of(event, "step"),
                    state = state
                );
                println!("{}", s.status(step_color(state), &line));
            }
            "agent_message" => {
                if self.streaming.take().is_some() {
                    println!();
                } else {
                    println!(
                        "{}",
                        s.cyan(&t!(
                            "cli.watch.message",
                            agent = str_of(event, "agent"),
                            step = str_of(event, "step")
                        ))
                    );
                    println!("{}", str_of(event, "text"));
                }
            }
            "tool_call" => println!(
                "{}",
                s.dim(&t!(
                    "cli.watch.tool",
                    agent = str_of(event, "agent"),
                    tool = str_of(event, "tool")
                ))
            ),
            "artifact_written" => println!(
                "{}",
                s.green(&t!(
                    "cli.watch.artifact",
                    name = str_of(event, "name"),
                    step = str_of(event, "step")
                ))
            ),
            "status_changed" => {
                let status = str_of(event, "status");
                let label = translate_or("cli.exec_status", status);
                println!(
                    "{}",
                    s.status(status, &t!("cli.watch.status", status = label))
                );
                if is_final(status) {
                    println!(
                        "{}",
                        s.bold(&s.status(status, &t!("cli.watch.finished", status = label)))
                    );
                    return Some(status.to_owned());
                }
            }
            "human_requested" => println!(
                "{}",
                s.magenta_bold(&t!(
                    "cli.watch.human",
                    request = str_of(event, "request"),
                    kind = str_of(event, "kind"),
                    prompt = str_of(event, "prompt")
                ))
            ),
            "human_answered" => println!(
                "{}",
                s.dim(&t!(
                    "cli.watch.answered",
                    request = str_of(event, "request")
                ))
            ),
            "permission_requested" => println!(
                "{}",
                s.magenta_bold(&t!(
                    "cli.watch.permission",
                    request = str_of(event, "request"),
                    agent = str_of(event, "agent"),
                    tool = str_of(event, "tool")
                ))
            ),
            "permission_answered" => println!(
                "{}",
                s.dim(&t!(
                    "cli.watch.permission_answered",
                    request = str_of(event, "request"),
                    decision = str_of(event, "decision")
                ))
            ),
            _ => {}
        }
        None
    }
}

fn step_color(state: &str) -> &'static str {
    match state {
        "succeeded" | "done" => "succeeded",
        "failed" => "failed",
        "skipped" | "cancelled" => "cancelled",
        _ => "running",
    }
}

/// Streams the execution until it reaches a final status or the stream closes.
pub async fn watch(client: &Client, execution: &str, from: u64) -> anyhow::Result<()> {
    // Fails early (and in the user's language) when the execution does not exist.
    client.get(&format!("/executions/{execution}")).await?;

    let url = format!(
        "ws://127.0.0.1:{}/api/v1/events?execution={execution}&since={from}",
        client.port()
    );
    let mut request = url
        .into_client_request()
        .map_err(|e| anyhow!(t!("cli.error.watch_failed", detail = e)))?;
    request.headers_mut().insert(
        "Authorization",
        HeaderValue::from_str(&format!("Bearer {}", client.token()))
            .map_err(|e| anyhow!(t!("cli.error.watch_failed", detail = e)))?,
    );
    let (mut socket, _) = connect_async(request)
        .await
        .map_err(|e| anyhow!(t!("cli.error.watch_failed", detail = e)))?;

    let style = Style::detect();
    println!("{}", style.dim(&t!("cli.watch.watching", id = execution)));
    let mut renderer = Renderer {
        style,
        streaming: None,
    };
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(frame) = serde_json::from_str::<Value>(text.as_str())
                        && renderer.frame(&frame).is_some()
                    {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | None => {
                    renderer.end_stream();
                    println!("{}", style.yellow(&t!("cli.watch.stopped")));
                    break;
                }
                Some(Ok(_)) => {}
                Some(Err(e)) => return Err(anyhow!(t!("cli.error.watch_failed", detail = e))),
            },
        }
    }
    renderer.end_stream();
    Ok(())
}
