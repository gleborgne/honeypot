//! `honeypot-listener`: listens to the microphone and writes what it hears. The app starts it.
//!
//! ```text
//! honeypot-listener listen <model folder> <data folder> [microphone id]
//! honeypot-listener devices
//! honeypot-listener download <model id> <folder>
//! ```
//!
//! It reads commands and writes events, one JSON object per line: see `honeypot-dictation`. The end
//! of its input ends it.

mod download;
mod engine;
mod listen;
mod microphone;
mod watch;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;
use std::process::ExitCode;

use honeypot_dictation::{Event, Problem, known};

/// Why the program stops.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failure {
    problem: Problem,
    detail: String,
}

impl Failure {
    fn new(problem: Problem, detail: impl ToString) -> Self {
        Self {
            problem,
            detail: detail.to_string(),
        }
    }

    fn say(self) {
        say(&Event::Error {
            problem: self.problem,
            detail: self.detail,
        });
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let word = |at: usize| args.get(at).and_then(|a| a.to_str());
    let result = match (word(0), args.len()) {
        (Some("listen"), 3 | 4) => listen::run(Path::new(&args[1]), Path::new(&args[2]), word(3)),
        (Some("devices"), 1) => microphone::devices().map(|devices| {
            say(&Event::Devices { devices });
        }),
        (Some("download"), 3) => match word(1).and_then(known) {
            Some(model) => {
                listen::end_with_the_app();
                download::download(
                    model,
                    model.base,
                    Path::new(&args[2]),
                    &mut |done, total| {
                        say(&Event::Progress { done, total });
                    },
                )
                .map(|()| say(&Event::Downloaded))
            }
            None => Err(Failure::new(Problem::Program, "unknown model")),
        },
        _ => Err(Failure::new(Problem::Program, "unknown arguments")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            failure.say();
            ExitCode::FAILURE
        }
    }
}

/// Writes an event. Any thread may do it: a line is written whole.
fn say(event: &Event) {
    let Ok(line) = serde_json::to_string(event) else {
        return;
    };
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        // The app is gone.
        std::process::exit(0);
    }
}
