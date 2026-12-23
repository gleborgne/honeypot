//! A shell started in a folder, and its screen. The shell stops with the session.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, TermMode, viewport_to_point};
use alacritty_terminal::tty::{self, Options};
use alacritty_terminal::vte::ansi::{ClearMode, Handler, Rgb};

use crate::colors::Palette;
use crate::keys::{self, Press};
use crate::links::{self, Link};
use crate::mouse::{self, Act, Mouse};
use crate::running::{Watch, any_alive};
use crate::screen::{self, Screen};
use crate::search::Finder;
use crate::shell::{hear_interrupts, shell};

/// Lines of the past kept.
const HISTORY: usize = 10_000;
/// How long to wait for the programs of a stopped shell.
const LAST_WORDS: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum TerminalError {
    #[error("{0}: not found")]
    NoFolder(String),
    #[error("cannot start the shell: {0}")]
    Start(#[from] std::io::Error),
}

/// How many characters fit, and the size of one in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: usize,
    pub rows: usize,
    pub cell: (u16, u16),
}

impl Size {
    /// The grid breaks under two columns, and Windows counts in 16 bits.
    fn checked(self) -> Self {
        Self {
            columns: self.columns.clamp(2, 1000),
            rows: self.rows.clamp(1, 1000),
            ..self
        }
    }

    fn window(self) -> WindowSize {
        WindowSize {
            num_lines: self.rows as u16,
            num_cols: self.columns as u16,
            cell_width: self.cell.0,
            cell_height: self.cell.1,
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

/// What a session starts with.
pub struct Start<'a> {
    pub folder: &'a Path,
    pub size: Size,
    /// Asked again at each drawing: the theme of the app may change while the shell runs.
    pub palette: fn() -> Palette,
    /// Called from another thread each time the screen changes.
    pub changed: Box<dyn Fn() + Send + Sync>,
}

/// A place on the screen: a row, a column, and the half of the character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spot {
    pub row: usize,
    pub column: usize,
    pub right_half: bool,
}

/// How far to go in the past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Up when positive.
    Lines(i32),
    PageUp,
    PageDown,
}

struct Shared {
    /// Known once the thread that reads the shell is ready.
    input: OnceLock<EventLoopSender>,
    size: Mutex<Size>,
    palette: fn() -> Palette,
    ended: AtomicBool,
    changed: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn send(&self, bytes: Vec<u8>) {
        if let Some(input) = self.input.get().filter(|_| !bytes.is_empty()) {
            // Fails when the shell is over: nobody reads.
            let _ = input.send(Msg::Input(bytes.into()));
        }
    }

    fn size(&self) -> Size {
        *self.size.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Clone)]
struct Listener(Arc<Shared>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let shared = &self.0;
        match event {
            Event::PtyWrite(answer) => shared.send(answer.into_bytes()),
            // A program asks whether the window is dark.
            Event::ColorRequest(index, answer) => {
                let [_, r, g, b] = (shared.palette)().at(index).to_be_bytes();
                shared.send(answer(Rgb { r, g, b }).into_bytes());
            }
            Event::TextAreaSizeRequest(answer) => {
                shared.send(answer(shared.size().window()).into_bytes());
            }
            Event::ChildExit(_) | Event::Exit => {
                shared.ended.store(true, Ordering::Release);
                (shared.changed)();
            }
            Event::Wakeup => (shared.changed)(),
            _ => {}
        }
    }
}

pub struct Session {
    term: Arc<FairMutex<Term<Listener>>>,
    shared: Arc<Shared>,
    watch: Watch,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(input) = self.shared.input.get() {
            // The thread ends and closes the pipe: the shell and its command stop.
            let _ = input.send(Msg::Shutdown);
        }
    }
}

impl Session {
    pub fn start(start: Start<'_>) -> Result<Self, TerminalError> {
        // One kind of separator: PowerShell shows the path as it was given.
        let folder: PathBuf = start.folder.components().collect();
        if !folder.is_dir() {
            return Err(TerminalError::NoFolder(folder.display().to_string()));
        }
        let size = start.size.checked();
        let options = Options {
            shell: shell(),
            working_directory: Some(folder),
            drain_on_exit: true,
            env: [
                ("TERM", "xterm-256color"),
                ("COLORTERM", "truecolor"),
                ("TERM_PROGRAM", "HoneyPot"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
            #[cfg(windows)]
            escape_args: true,
        };
        hear_interrupts();
        let pty = tty::new(&options, size.window(), 0)?;
        let watch = Watch::new(&pty)?;
        let shared = Arc::new(Shared {
            input: OnceLock::new(),
            size: Mutex::new(size),
            palette: start.palette,
            ended: AtomicBool::new(false),
            changed: start.changed,
        });
        let config = Config {
            scrolling_history: HISTORY,
            // A program does not touch the clipboard of the person.
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        let listener = Listener(shared.clone());
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let reader = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let _ = shared.input.set(reader.channel());
        reader.spawn();
        Ok(Self {
            term,
            shared,
            watch,
        })
    }

    /// Stops the shell and its commands. The answer waits until they let go of their folder:
    /// call it away from the window thread.
    pub fn stop(self) -> impl FnOnce() + Send + 'static {
        let family = self.watch.family();
        drop(self);
        move || {
            let limit = Instant::now() + LAST_WORDS;
            while any_alive(&family) && Instant::now() < limit {
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    }

    /// `finder`: the search whose matches are marked.
    pub fn screen(&self, finder: Option<&mut Finder>) -> Screen {
        let term = self.term.lock();
        let marks = finder.map(|finder| finder.on_screen(&term));
        screen::read(&term, &(self.shared.palette)(), &marks.unwrap_or_default())
    }

    /// Goes `by` matches further, and brings the match on screen. 0: the one shown.
    pub fn find(&self, finder: &mut Finder, by: isize) {
        finder.step(&mut self.term.lock(), by);
    }

    /// Counts the matches again: the text changed.
    pub fn count(&self, finder: &mut Finder) {
        finder.count(&self.term.lock());
    }

    /// The web link at `spot`.
    pub fn link(&self, spot: Spot) -> Option<Link> {
        let term = self.term.lock();
        let inside = spot.row < term.screen_lines() && spot.column < term.columns();
        inside
            .then(|| place(&term, spot).0)
            .and_then(|point| links::at(&term, point))
    }

    /// A program has the whole screen: an editor, a pager.
    pub fn is_full_screen(&self) -> bool {
        !self.is_over() && self.term.lock().mode().contains(TermMode::ALT_SCREEN)
    }

    /// The shell is over; its text stays.
    pub fn is_over(&self) -> bool {
        self.shared.ended.load(Ordering::Acquire)
    }

    /// Says whether a command runs. It takes a few milliseconds: ask away from the window thread.
    pub fn watch(&self) -> Watch {
        self.watch.clone()
    }

    pub fn resize(&self, size: Size) {
        let size = size.checked();
        if self.shared.size() == size {
            return;
        }
        *self
            .shared
            .size
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = size;
        self.term.lock().resize(size);
        if let Some(input) = self.shared.input.get() {
            let _ = input.send(Msg::Resize(size.window()));
        }
    }

    /// Text typed by the person.
    pub fn write(&self, text: &str) {
        self.send(text.as_bytes().to_vec());
    }

    /// Sends a key; `false`: it is not one for the shell.
    pub fn press(&self, press: Press<'_>) -> bool {
        let application = self.term.lock().mode().contains(TermMode::APP_CURSOR);
        let bytes = keys::bytes(press, application);
        let sent = bytes.is_some();
        if let Some(bytes) = bytes {
            self.send(bytes);
        }
        sent
    }

    pub fn paste(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        self.send(keys::paste(text, bracketed));
    }

    /// Ctrl+C.
    pub fn interrupt(&self) {
        self.send(vec![0x03]);
    }

    /// What the person sends shows: back to the last line, nothing selected.
    fn send(&self, bytes: Vec<u8>) {
        let mut term = self.term.lock();
        term.selection = None;
        term.scroll_display(Scroll::Bottom);
        drop(term);
        self.shared.send(bytes);
    }

    /// Forgets the text. `idle`: the shell waits, it writes its prompt again at the top.
    pub fn clear(&self, idle: bool) {
        let mut term = self.term.lock();
        term.selection = None;
        term.clear_screen(ClearMode::All);
        term.clear_screen(ClearMode::Saved);
        drop(term);
        if idle && !self.is_over() {
            // Ctrl+L.
            self.shared.send(vec![0x0C]);
        }
    }

    /// Goes in the past.
    pub fn scroll(&self, step: Step) {
        self.term.lock().scroll_display(match step {
            Step::Lines(lines) => Scroll::Delta(lines),
            Step::PageUp => Scroll::PageUp,
            Step::PageDown => Scroll::PageDown,
        });
    }

    /// The wheel over `spot`, up when positive. A program that takes the whole screen gets it.
    pub fn wheel(&self, lines: i32, spot: Spot) {
        let mode = *self.term.lock().mode();
        let times = lines.unsigned_abs() as usize;
        let turn = Mouse {
            act: if lines > 0 {
                Act::WheelUp
            } else {
                Act::WheelDown
            },
            alt: false,
            ctrl: false,
        };
        if let Some(turn) = mouse::bytes(turn, spot, mode).filter(|_| !self.is_over()) {
            self.shared.send(turn.repeat(times));
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let press = Press {
                key: if lines > 0 { "up" } else { "down" },
                ..Press::default()
            };
            let arrow = keys::bytes(press, mode.contains(TermMode::APP_CURSOR));
            self.shared.send(arrow.unwrap_or_default().repeat(times));
        } else {
            self.scroll(Step::Lines(lines));
        }
    }

    /// Sends what the mouse did; `false`: no program wants it, or the person reads the past.
    pub fn mouse(&self, mouse: Mouse, spot: Spot) -> bool {
        let mut term = self.term.lock();
        if self.is_over() || term.grid().display_offset() > 0 {
            return false;
        }
        let spot = Spot {
            row: spot.row.min(term.screen_lines() - 1),
            column: spot.column.min(term.columns() - 1),
            ..spot
        };
        let Some(bytes) = mouse::bytes(mouse, spot, *term.mode()) else {
            return false;
        };
        if matches!(mouse.act, Act::Press(_)) {
            term.selection = None;
        }
        drop(term);
        self.shared.send(bytes);
        true
    }

    /// Starts a selection: characters, words (2 clicks) or lines (3).
    pub fn select(&self, spot: Spot, clicks: usize) {
        let kind = match clicks {
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let mut term = self.term.lock();
        let (point, side) = place(&term, spot);
        term.selection = Some(Selection::new(kind, point, side));
    }

    pub fn select_to(&self, spot: Spot) {
        let mut term = self.term.lock();
        let (point, side) = place(&term, spot);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    /// The selected text.
    pub fn selected(&self) -> Option<String> {
        self.term
            .lock()
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    pub fn unselect(&self) {
        self.term.lock().selection = None;
    }
}

fn place(term: &Term<Listener>, spot: Spot) -> (Point, Side) {
    let row = spot.row.min(term.screen_lines() - 1);
    let last = term.columns() - 1;
    let side = if spot.right_half || spot.column > last {
        Side::Right
    } else {
        Side::Left
    };
    let at = Point::new(row, Column(spot.column.min(last)));
    (viewport_to_point(term.grid().display_offset(), at), side)
}
