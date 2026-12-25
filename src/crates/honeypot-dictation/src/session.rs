//! `honeypot-listener`, seen from the app: a child program that dies with it.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use honeypot_process::{SpawnSpec, SupervisedChild};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader, Lines};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::protocol::{Command, Event, Problem};

/// The file name of the program, next to the one of the app.
pub const PROGRAM: &str = if cfg!(windows) {
    "honeypot-listener.exe"
} else {
    "honeypot-listener"
};

/// The last lines of its error output, told when it ends by itself.
const TOLD_LINES: usize = 8;

/// What to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenerSpec {
    /// Writes what the microphone hears. `data`: a folder for the voice detector.
    Listen {
        model: PathBuf,
        data: PathBuf,
        device: Option<String>,
    },
    /// Names the microphones.
    Devices,
    /// Downloads a model of [`KNOWN`](crate::KNOWN) into the folder `to`.
    Download { model: String, to: PathBuf },
}

impl ListenerSpec {
    fn args(&self) -> Vec<OsString> {
        match self {
            Self::Listen {
                model,
                data,
                device,
            } => {
                let mut args = vec!["listen".into(), model.into(), data.into()];
                args.extend(device.as_ref().map(OsString::from));
                args
            }
            Self::Devices => vec!["devices".into()],
            Self::Download { model, to } => vec!["download".into(), model.into(), to.into()],
        }
    }
}

/// The running program. Dropped, it is stopped.
#[derive(Debug)]
pub struct Listener {
    commands: UnboundedSender<Command>,
}

impl Listener {
    /// Starts `program`. Its events come on the channel, which closes when it ends. An end
    /// nobody asked for gives an [`Event::Error`] first.
    pub fn start(program: &Path, spec: &ListenerSpec) -> (Self, UnboundedReceiver<Event>) {
        let (commands, orders) = unbounded_channel();
        let (events, received) = unbounded_channel();
        let spec = SpawnSpec::new(program).args(spec.args());
        let failed = events.clone();
        let started = std::thread::Builder::new()
            .name("dictation".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(run(&spec, orders, &events)),
                    Err(e) => fail(&events, Problem::Program, &e.to_string()),
                }
            });
        if let Err(e) = started {
            fail(&failed, Problem::Program, &e.to_string());
        }
        (Self { commands }, received)
    }

    pub fn send(&self, command: Command) {
        // Gone: the end of its events says so.
        let _ = self.commands.send(command);
    }
}

fn fail(events: &UnboundedSender<Event>, problem: Problem, detail: &str) {
    let detail = detail.to_owned();
    let _ = events.send(Event::Error { problem, detail });
}

async fn run(
    spec: &SpawnSpec,
    mut orders: UnboundedReceiver<Command>,
    events: &UnboundedSender<Event>,
) {
    let mut child = match SupervisedChild::spawn(spec) {
        Ok(child) => child,
        Err(e) => return fail(events, Problem::Program, &e.to_string()),
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return;
    };
    let mut out = BufReader::new(stdout).lines();
    let mut err = BufReader::new(stderr).lines();
    let mut told = VecDeque::new();
    let mut err_open = true;
    // The last thing it said explains its end: a list, a finished download, an error.
    let mut explained = false;
    loop {
        tokio::select! {
            order = orders.recv() => {
                // The app let go of it: dropping the child stops it.
                let Some(order) = order else { return };
                let mut line = serde_json::to_string(&order).unwrap_or_default();
                line.push('\n');
                // Refused: it is ending, and its output says why.
                let _ = stdin.write_all(line.as_bytes()).await;
            }
            line = out.next_line() => {
                let Ok(Some(line)) = line else { break };
                // The libraries may write there too.
                let Ok(event) = serde_json::from_str::<Event>(&line) else { continue };
                explained = matches!(
                    event,
                    Event::Error { .. } | Event::Devices { .. } | Event::Downloaded
                );
                if events.send(event).is_err() {
                    return;
                }
            }
            line = err.next_line(), if err_open => err_open = keep(line, &mut told),
        }
    }
    if explained {
        return;
    }
    let rest = drain(&mut err, &mut told);
    let _ = tokio::time::timeout(Duration::from_secs(1), rest).await;
    fail(events, Problem::Crashed, &Vec::from(told).join("\n"));
}

async fn drain<R: AsyncRead + Unpin>(err: &mut Lines<BufReader<R>>, told: &mut VecDeque<String>) {
    while keep(err.next_line().await, told) {}
}

/// Keeps a line of the error output; `false`: there is no other.
fn keep(line: std::io::Result<Option<String>>, told: &mut VecDeque<String>) -> bool {
    let Ok(Some(line)) = line else { return false };
    if told.len() == TOLD_LINES {
        told.pop_front();
    }
    told.push_back(line);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_program_says_so() {
        let (_listener, mut events) =
            Listener::start(Path::new("no-such-listener"), &ListenerSpec::Devices);
        let event = events.blocking_recv();
        assert!(matches!(
            event,
            Some(Event::Error {
                problem: Problem::Program,
                ..
            })
        ));
        assert_eq!(events.blocking_recv(), None);
    }

    #[test]
    fn the_microphone_comes_last() {
        let spec = |device: Option<&str>| ListenerSpec::Listen {
            model: "m".into(),
            data: "d".into(),
            device: device.map(str::to_owned),
        };
        assert_eq!(spec(None).args(), ["listen", "m", "d"]);
        assert_eq!(spec(Some("x")).args(), ["listen", "m", "d", "x"]);
    }
}
