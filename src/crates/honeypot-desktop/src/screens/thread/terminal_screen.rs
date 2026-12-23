//! The screen of a terminal: it starts the shell, paints its text, and sends it the keys and the
//! wheel. What stands around it (head, questions) is in `terminal.rs`.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_terminal::keys::Press;
use honeypot_terminal::{
    CursorShape, Palette, Piece, Screen, Session, Size as Grid, Spot, Start, Step, TerminalError,
    Watch,
};
use tokio::sync::Notify;

use crate::app::primary;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

const TEXT_SIZE: f32 = 13.;
const LINE: f32 = 21.;
const SIDE: f32 = 24.;
const TOP: f32 = 14.;
/// Between two drawings of a shell that writes without end.
const FRAME: Duration = Duration::from_millis(16);
/// How often to ask whether a command runs.
const LOOK: Duration = Duration::from_secs(1);

const PALETTE: Palette = Palette {
    text: theme::TEXT,
    background: theme::SURFACE,
    selection: theme::BUBBLE_YOU,
    ansi: [
        theme::TEXT,
        theme::DANGER,
        theme::SUCCESS_TEXT,
        theme::LINK,
        theme::WRITE,
        theme::CODE_TYPE,
        theme::CODE_FUNCTION,
        theme::BORDER,
        theme::TEXT_SUBTLE,
        theme::DANGER,
        theme::SUCCESS,
        theme::LINK,
        theme::RUNNING,
        theme::CODE_TYPE,
        theme::CODE_FUNCTION,
        theme::SURFACE,
    ],
};

/// The keys of the app that belong to the shell while it has the keyboard. Closing the tab moves
/// to Ctrl+Shift+W; Ctrl+T, Ctrl+Tab and Ctrl+1 to 4 stay with the app.
pub(super) fn key_bindings() -> Vec<KeyBinding> {
    [
        primary!("n"),
        primary!("f"),
        primary!("w"),
        "escape",
        "tab",
        "shift-tab",
    ]
    .into_iter()
    .map(|key| KeyBinding::new(key, NoAction, Some("Terminal")))
    .collect()
}

pub struct TerminalScreen {
    folder: PathBuf,
    /// Starts at the first drawing, once its size is known.
    session: Option<Session>,
    error: Option<SharedString>,
    grid: Option<Grid>,
    running: bool,
    /// "A command is still running": asked before closing the tab.
    pub(super) asking: bool,
    pub(super) focus: FocusHandle,
    /// Where the text was drawn last.
    area: Bounds<Pixels>,
    cell: Pixels,
    caret: Bounds<Pixels>,
    /// What an input method is composing.
    marked: String,
    dragging: bool,
    /// The part of a line the wheel turned.
    turned: f32,
    changed: Arc<Notify>,
    _tasks: [Task<()>; 2],
}

impl TerminalScreen {
    pub(super) fn new(folder: PathBuf, cx: &mut Context<Self>) -> Self {
        let changed = Arc::new(Notify::new());
        let heard = changed.clone();
        let redraw = cx.spawn(async move |this, cx| {
            loop {
                heard.notified().await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
                cx.background_executor().timer(FRAME).await;
            }
        });
        let look = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK).await;
                let Ok(watch) = this.read_with(cx, |this, _| this.watch()) else {
                    return;
                };
                let answer = cx
                    .background_executor()
                    .spawn(async move { watch.is_some_and(|w| w.is_running()) });
                let running = answer.await;
                let told = this.update(cx, |this, cx| {
                    if this.running != running {
                        this.running = running;
                        cx.notify();
                    }
                });
                if told.is_err() {
                    return;
                }
            }
        });
        Self {
            folder,
            session: None,
            error: None,
            grid: None,
            running: false,
            asking: false,
            focus: cx.focus_handle(),
            area: Bounds::default(),
            cell: px(8.),
            caret: Bounds::default(),
            marked: String::new(),
            dragging: false,
            turned: 0.,
            changed,
            _tasks: [redraw, look],
        }
    }

    fn live(&self) -> Option<&Session> {
        self.session.as_ref().filter(|s| !s.is_over())
    }

    fn watch(&self) -> Option<Watch> {
        self.live().map(Session::watch)
    }

    /// The shell is over: `exit`, or it could not start.
    pub(super) fn is_over(&self) -> bool {
        self.error.is_some() || self.session.as_ref().is_some_and(Session::is_over)
    }

    pub(super) fn error(&self) -> Option<SharedString> {
        self.error.clone()
    }

    /// As it was seen less than a second ago.
    pub(super) fn is_running(&self) -> bool {
        self.running && !self.is_over()
    }

    /// Asks the system now: before stopping the shell.
    pub(super) fn runs_now(&self) -> bool {
        self.watch().is_some_and(|w| w.is_running())
    }

    pub(super) fn interrupt(&self) {
        if let Some(session) = self.live() {
            session.interrupt();
        }
    }

    pub(super) fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.clear(!self.runs_now());
        }
        cx.notify();
    }

    /// A new shell in the same folder.
    pub(super) fn start_again(&mut self, cx: &mut Context<Self>) {
        self.session = None;
        self.error = None;
        self.running = false;
        cx.notify();
    }

    /// Stops the shell; the answer waits until its folder is free.
    pub(super) fn stop(&mut self) -> Option<impl FnOnce() + Send + use<>> {
        self.session.take().map(Session::stop)
    }

    fn start(&mut self, grid: Grid) {
        let changed = self.changed.clone();
        let started = Session::start(Start {
            folder: &self.folder,
            size: grid,
            palette: PALETTE,
            changed: Box::new(move || changed.notify_one()),
        });
        match started {
            Ok(session) => self.session = Some(session),
            Err(error) => {
                self.error = Some(match error {
                    TerminalError::NoFolder(folder) => {
                        trf("ui.terminal.no_folder", &[("folder", folder)])
                    }
                    TerminalError::Start(error) => error.to_string().into(),
                });
                // The page around it has to say so.
                self.changed.notify_one();
            }
        }
    }

    /// Gives the shell the room it has; returns what to paint.
    fn fit(&mut self, area: Bounds<Pixels>, cell: Pixels) -> Screen {
        self.area = area;
        self.cell = cell;
        let grid = Grid {
            columns: (area.size.width / cell).floor() as usize,
            rows: (area.size.height / px(LINE)).floor() as usize,
            cell: (f32::from(cell).round() as u16, LINE as u16),
        };
        // A tab about to show: no room yet.
        if grid.columns >= 2 && grid.rows >= 1 {
            match &self.session {
                None if self.error.is_none() => self.start(grid),
                Some(session) if !session.is_over() => {
                    session.resize(grid);
                    self.grid = Some(grid);
                }
                // The text of a stopped shell only gets shorter when it no longer fits.
                Some(session) => {
                    if let Some(last) = self.grid.filter(|_| grid.rows < used(&session.screen())) {
                        let grid = Grid {
                            rows: grid.rows,
                            ..last
                        };
                        session.resize(grid);
                        self.grid = Some(grid);
                    }
                }
                None => {}
            }
        }
        let screen = self.session.as_ref().map(Session::screen);
        let screen = screen.unwrap_or_default();
        self.caret = screen.cursor.as_ref().map_or_else(Bounds::default, |at| {
            cells(area.origin, cell, at.row, at.column, at.columns)
        });
        screen
    }

    fn spot(&self, at: Point<Pixels>) -> Spot {
        let at = at - self.area.origin;
        let column = (at.x / self.cell).max(0.);
        Spot {
            row: (at.y / px(LINE)).max(0.) as usize,
            column: column as usize,
            right_half: column.fract() >= 0.5,
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        window.prevent_default();
        let spot = self.spot(event.position);
        if let Some(session) = &self.session {
            if event.modifiers.shift {
                session.select_to(spot);
            } else {
                session.select(spot, event.click_count);
            }
            self.dragging = true;
        }
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.dragging = false;
            return;
        }
        if let Some(session) = &self.session {
            // Past an edge, the text follows.
            if event.position.y < self.area.top() {
                session.scroll(Step::Lines(1));
            } else if event.position.y > self.area.bottom() {
                session.scroll(Step::Lines(-1));
            }
            session.select_to(self.spot(event.position));
        }
        cx.notify();
    }

    fn turn(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.turned += event.delta.pixel_delta(px(LINE)).y / px(LINE);
        let lines = self.turned.trunc();
        self.turned -= lines;
        if let Some(session) = self.session.as_ref().filter(|_| lines != 0.) {
            session.wheel(lines as i32, self.spot(event.position));
            cx.notify();
        }
        cx.stop_propagation();
    }

    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let Some(session) = &self.session else {
            return false;
        };
        let Some(text) = session.selected() else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        session.unselect();
        cx.notify();
        true
    }

    fn paste_text(&self, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        if let (Some(session), Some(text)) = (self.live(), text) {
            session.paste(&text);
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let (key, held) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        if self.act(key, held, cx) {
            cx.stop_propagation();
            return;
        }
        // Left to the app, or to the system that makes a character of it (AltGr, Option).
        let composes = cfg!(target_os = "macos") && held.alt && key.chars().count() == 1;
        if held.platform || event.prefer_character_input || composes || !self.marked.is_empty() {
            return;
        }
        let press = Press {
            key,
            ctrl: held.control,
            alt: held.alt,
            shift: held.shift,
        };
        if self.live().is_some_and(|session| session.press(press)) {
            cx.stop_propagation();
        }
    }

    /// The keys that act on the text instead of going to the shell.
    fn act(&mut self, key: &str, held: Modifiers, cx: &mut Context<Self>) -> bool {
        let mac = cfg!(target_os = "macos");
        // Ctrl+Shift+C and V are the ones of the Linux terminals.
        let explicit = if mac {
            held.platform
        } else {
            held.control && held.shift
        };
        let plain = !mac && held.control && !held.shift;
        match key {
            _ if held.alt => return false,
            "c" if explicit => {
                self.copy(cx);
            }
            // Nothing selected: Ctrl+C stops the command.
            "c" if plain => return self.copy(cx),
            "v" if explicit || plain => self.paste_text(cx),
            "insert" if held.shift => self.paste_text(cx),
            "pageup" | "pagedown" if held.shift => {
                if let Some(session) = &self.session {
                    session.scroll(if key == "pageup" {
                        Step::PageUp
                    } else {
                        Step::PageDown
                    });
                    cx.notify();
                }
            }
            _ => return false,
        }
        true
    }
}

/// Rows down to the last one with a text.
fn used(screen: &Screen) -> usize {
    let last = screen.rows.iter().rposition(|row| !row.pieces.is_empty());
    last.map_or(1, |ix| ix + 1)
}

/// The rectangle of `columns` characters.
fn cells(
    origin: Point<Pixels>,
    cell: Pixels,
    row: usize,
    column: usize,
    columns: usize,
) -> Bounds<Pixels> {
    let corner = point(cell * column as f32, px(LINE) * row as f32);
    Bounds::new(origin + corner, size(cell * columns as f32, px(LINE)))
}

impl EntityInputHandler for TerminalScreen {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.marked.is_empty()).then(|| 0..self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked.clear();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if let Some(session) = self.live().filter(|_| !text.is_empty()) {
            session.write(text);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        text.clone_into(&mut self.marked);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.caret)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalScreen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // What follows a stopped shell stands right under its text.
        let over = (self.session.as_ref()).filter(|session| session.is_over());
        let height = over.map(|session| used(&session.screen()) as f32 * LINE + 2. * TOP);
        let (fitted, painted) = (cx.entity(), cx.entity());
        div()
            .id("terminal")
            .key_context("Terminal")
            .track_focus(&self.focus)
            .role(Role::Terminal)
            .aria_label(tr("ui.terminal.screen"))
            .flex_1()
            .min_h_0()
            .when_some(height, |d, height| d.max_h(px(height)))
            .px(px(SIDE))
            .py(px(TOP))
            .overflow_hidden()
            .cursor_text()
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(|this, event, _, cx| this.turn(event, cx)))
            .child(
                canvas(
                    move |area, window, cx| {
                        let text = window.text_system().clone();
                        let id = text.resolve_font(&font(theme::MONO));
                        let cell = text.ch_advance(id, px(TEXT_SIZE)).unwrap_or(px(8.));
                        fitted.update(cx, |this, _| this.fit(area, cell))
                    },
                    move |area, screen, window, cx| paint(&painted, area, &screen, window, cx),
                )
                .size_full(),
            )
    }
}

fn paint(
    entity: &Entity<TerminalScreen>,
    area: Bounds<Pixels>,
    screen: &Screen,
    window: &mut Window,
    cx: &mut App,
) {
    let this = entity.read(cx);
    let (cell, focus) = (this.cell, this.focus.clone());
    let (dragging, live, marked) = (this.dragging, this.live().is_some(), this.marked.clone());
    let origin = area.origin;
    window.handle_input(&focus, ElementInputHandler::new(area, entity.clone()), cx);
    if dragging {
        let (moved, released) = (entity.clone(), entity.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                moved.update(cx, |this, cx| this.drag(event, cx));
            }
        });
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                released.update(cx, |this, _| this.dragging = false);
            }
        });
    }
    for (y, row) in screen.rows.iter().enumerate() {
        for band in &row.fills {
            let place = cells(origin, cell, y, band.column, band.columns);
            window.paint_quad(fill(place, c(band.color)));
        }
        for piece in &row.pieces {
            let at = cells(origin, cell, y, piece.column, piece.columns).origin;
            paint_piece(piece, at, cell, window, cx);
        }
    }
    if let Some(cursor) = screen.cursor.as_ref().filter(|_| live) {
        let place = cells(origin, cell, cursor.row, cursor.column, cursor.columns);
        let ink = c(theme::TEXT);
        if !focus.is_focused(window) {
            window.paint_quad(outline(place, ink, BorderStyle::Solid));
        } else {
            let mut mark = place;
            match cursor.shape {
                CursorShape::Block => {}
                CursorShape::Bar => mark.size.width = px(2.),
                CursorShape::Underline => {
                    mark.origin.y += px(LINE - 2.);
                    mark.size.height = px(2.);
                }
            }
            window.paint_quad(fill(mark, ink));
            if cursor.shape == CursorShape::Block {
                paint_text(&cursor.text, theme::SURFACE, place.origin, window, cx);
            }
        }
        if !marked.is_empty() {
            let width = cell * marked.chars().count() as f32;
            let under = Bounds::new(place.origin, size(width, px(LINE)));
            window.paint_quad(fill(under, c(theme::BUBBLE_YOU)));
            paint_text(&marked, theme::TEXT, place.origin, window, cx);
        }
    }
    paint_thumb(area, screen, window);
}

/// Where the screen is in the past; nothing at the last line.
fn paint_thumb(area: Bounds<Pixels>, screen: &Screen, window: &mut Window) {
    if screen.back == 0 {
        return;
    }
    let all = (screen.history + screen.rows.len()) as f32;
    let above = screen.history.saturating_sub(screen.back) as f32;
    let height = area.size.height;
    let length = (height * (screen.rows.len() as f32 / all)).max(px(24.));
    let top = (height * (above / all)).min(height - length);
    let place = Bounds::new(
        point(area.right() + px(SIDE - 10.), area.top() + top),
        size(px(6.), length),
    );
    window.paint_quad(fill(place, c(theme::BORDER_STRONG)).corner_radii(px(3.)));
}

fn paint_piece(piece: &Piece, at: Point<Pixels>, cell: Pixels, window: &mut Window, cx: &mut App) {
    let runs: Vec<TextRun> = piece
        .runs
        .iter()
        .map(|run| {
            let color = c(run.color);
            let mut face = font(theme::MONO);
            if run.bold {
                face.weight = FontWeight::BOLD;
            }
            if run.italic {
                face.style = FontStyle::Italic;
            }
            TextRun {
                len: run.len,
                font: face,
                color,
                background_color: None,
                underline: run.underline.then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: run.strike.then_some(StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(color),
                }),
            }
        })
        .collect();
    // One character per column, whatever the font says. A wide one is alone in its piece.
    let step = (piece.text.chars().count() == piece.columns).then_some(cell);
    let text = piece.text.clone().into();
    let line = window
        .text_system()
        .shape_line(text, px(TEXT_SIZE), &runs, step);
    let _ = line.paint(at, px(LINE), TextAlign::Left, None, window, cx);
}

fn paint_text(text: &str, color: u32, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let run = TextRun {
        len: text.len(),
        font: font(theme::MONO),
        color: c(color),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let text = text.to_owned().into();
    let line = window
        .text_system()
        .shape_line(text, px(TEXT_SIZE), &[run], None);
    let _ = line.paint(at, px(LINE), TextAlign::Left, None, window, cx);
}

/// The folder of a terminal on this machine.
pub(super) fn folder_of(dir: &str, inside: &str) -> PathBuf {
    let folder = Path::new(dir).join(inside);
    // The folders of the demo data do not exist.
    if super::terminal::is_demo() && !folder.is_dir() {
        return std::env::temp_dir();
    }
    folder
}
