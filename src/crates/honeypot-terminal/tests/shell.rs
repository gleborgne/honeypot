//! A real shell of this machine, in an empty folder.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use honeypot_terminal::{
    Act, Button, Finder, Mouse, Palette, Row, Session, Size, Spot, Start, TerminalError,
};

const SIZE: Size = Size {
    columns: 100,
    rows: 20,
    cell: (8, 20),
};
const PALETTE: Palette = Palette {
    text: 0,
    background: 0xFFFFFF,
    selection: 0xDCE8FF,
    found: 0xFDF1DB,
    found_here: 0xE9A422,
    ansi: [0; 16],
};

fn start(folder: &std::path::Path) -> (Session, Arc<AtomicUsize>) {
    let changes = Arc::new(AtomicUsize::new(0));
    let seen = changes.clone();
    let session = Session::start(Start {
        folder,
        size: SIZE,
        palette: || PALETTE,
        changed: Box::new(move || {
            seen.fetch_add(1, Ordering::Relaxed);
        }),
    })
    .expect("the shell starts");
    (session, changes)
}

fn text(session: &Session) -> String {
    let rows = session.screen(None).rows;
    rows.iter().map(|row| Row::text(row) + "\n").collect()
}

/// A shell takes a while to start on a loaded machine.
fn wait(session: &Session, what: &str, done: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < limit, "no {what} in:\n{}", text(session));
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn prompt(session: &Session) {
    wait(session, "prompt", || !text(session).trim().is_empty());
}

#[test]
fn a_command_runs_in_the_folder_and_its_text_is_selected() {
    let folder = tempfile::tempdir().expect("folder");
    std::fs::write(folder.path().join("honey.txt"), "").expect("file");
    let (session, changes) = start(folder.path());
    prompt(&session);
    session.write("ls\r");
    wait(&session, "file", || text(&session).contains("honey.txt"));
    assert!(changes.load(Ordering::Relaxed) > 0);

    let rows = session.screen(None).rows;
    let (row, column) = rows
        .iter()
        .enumerate()
        .find_map(|(ix, row)| Some((ix, row.text().find("honey.txt")?)))
        .expect("shown");
    let spot = |column, right_half| Spot {
        row,
        column,
        right_half,
    };
    session.select(spot(column, false), 1);
    session.select_to(spot(column + 4, true));
    assert_eq!(session.selected().as_deref(), Some("honey"));
    session.unselect();
    assert_eq!(session.selected(), None);

    let mut finder = Finder::new("HONEY.TXT");
    session.find(&mut finder, 0);
    assert_eq!(finder.total(), 1);
    assert_eq!(session.link(spot(column, false)), None);
    let press = Mouse {
        act: Act::Press(Button::Left),
        alt: false,
        ctrl: false,
    };
    assert!(!session.mouse(press, spot(column, false)), "nobody asked");

    session.clear(true);
    wait(&session, "empty screen", || {
        !text(&session).contains("honey.txt") && !text(&session).trim().is_empty()
    });
}

#[test]
fn a_command_is_seen_stopped_and_the_shell_ends() {
    let folder = tempfile::tempdir().expect("folder");
    let (session, _) = start(folder.path());
    prompt(&session);
    let watch = session.watch();
    wait(&session, "quiet shell", || !watch.is_running());
    session.write(if cfg!(windows) {
        "ping -n 100 127.0.0.1\r"
    } else {
        "sleep 100\r"
    });
    wait(&session, "command", || watch.is_running());
    if cfg!(windows) {
        // The process exists before the console is its own: until it writes, the key may reach
        // nobody. The line typed and the title of `ping` name the address too.
        let answers = || text(&session).matches("127.0.0.1").count() > 2;
        wait(&session, "answer of the command", answers);
    }
    session.interrupt();
    wait(&session, "stopped command", || !watch.is_running());
    if cfg!(windows) {
        // PowerShell forgets what is typed between the stop and its next prompt.
        wait(&session, "new prompt", || {
            let text = text(&session);
            text.trim_end()
                .lines()
                .last()
                .is_some_and(|line| line.starts_with("PS "))
        });
    }

    session.resize(Size {
        columns: 60,
        ..SIZE
    });
    session.write("exit\r");
    wait(&session, "end", || session.is_over());
    assert!(text(&session).contains("exit"), "the text stays");
}

#[test]
fn a_folder_that_went_away_is_an_error() {
    let error = Session::start(Start {
        folder: std::path::Path::new("/no/such/honeypot"),
        size: SIZE,
        palette: || PALETTE,
        changed: Box::new(|| {}),
    })
    .err();
    assert!(matches!(error, Some(TerminalError::NoFolder(_))));
}

#[test]
fn a_stopped_shell_lets_its_folder_go() {
    let folder = tempfile::tempdir().expect("folder");
    let (session, _) = start(folder.path());
    prompt(&session);
    let watch = session.watch();
    session.write(if cfg!(windows) {
        "ping -n 100 127.0.0.1\r"
    } else {
        "sleep 100\r"
    });
    wait(&session, "command", || watch.is_running());
    session.stop()();
    folder.close().expect("nobody holds the folder");
}
