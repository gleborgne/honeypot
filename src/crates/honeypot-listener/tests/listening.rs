//! The program as the app uses it.

use std::path::Path;
use std::time::Instant;

use honeypot_dictation::{Command, Event, Listener, ListenerSpec, Problem};

const PROGRAM: &str = env!("CARGO_BIN_EXE_honeypot-listener");

#[test]
fn a_folder_without_a_model_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let spec = ListenerSpec::Listen {
        model: dir.path().join("model"),
        data: dir.path().join("data"),
        device: None,
    };
    let (_listener, mut events) = Listener::start(Path::new(PROGRAM), &spec);
    assert!(matches!(
        events.blocking_recv(),
        Some(Event::Error {
            problem: Problem::Model,
            ..
        })
    ));
    assert_eq!(events.blocking_recv(), None);
}

#[test]
fn an_unknown_model_is_not_downloaded() {
    let dir = tempfile::tempdir().unwrap();
    let spec = ListenerSpec::Download {
        model: "no-such-model".into(),
        to: dir.path().into(),
    };
    let (_listener, mut events) = Listener::start(Path::new(PROGRAM), &spec);
    assert!(matches!(
        events.blocking_recv(),
        Some(Event::Error {
            problem: Problem::Program,
            ..
        })
    ));
}

/// Needs a model, so not for the CI. In a shell where the program hears a file:
///
/// ```text
/// HONEYPOT_LISTENER_MODEL=<model folder> HONEYPOT_LISTENER_INPUT=<file.wav> \
///   cargo test -p honeypot-listener --test listening -- --ignored --nocapture
/// ```
#[test]
#[ignore = "needs a speech model"]
fn it_writes_what_it_hears() {
    let dir = tempfile::tempdir().unwrap();
    let model = std::env::var_os("HONEYPOT_LISTENER_MODEL").expect("HONEYPOT_LISTENER_MODEL");
    let spec = ListenerSpec::Listen {
        model: model.into(),
        data: dir.path().join("données"),
        device: None,
    };
    let start = Instant::now();
    let (listener, mut events) = Listener::start(Path::new(PROGRAM), &spec);
    listener.send(Command::Start);
    let (mut partial, mut last) = (0, String::new());
    while let Some(event) = events.blocking_recv() {
        if !matches!(event, Event::Level { .. }) {
            println!("{:>6} ms {event:?}", start.elapsed().as_millis());
        }
        match event {
            Event::Partial { .. } => partial += 1,
            Event::Final { text, .. } if !text.is_empty() => {
                last = text;
                listener.send(Command::Stop);
            }
            Event::Stopped => break,
            Event::Error { .. } => panic!("{event:?}"),
            _ => {}
        }
    }
    assert!(partial > 0 && !last.is_empty());
}
