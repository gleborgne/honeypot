//! The small window the shortcut opens over the program in front. What is written there becomes a
//! point on a task, or a new task ([`task`]). Its field, its search and the saving of a point are
//! those of the note of the app.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::TaskId;

use super::field::{self, Field};
use super::pick::{self, Chooser, Pick};
use super::{quick, row};
use crate::screens::close_task::project_of;
use crate::screens::description::{self, Incoming};
use crate::store::Store;
use crate::{appearance, foreground, prefs, quiet};
use honeypot_client::board::BoardTask;
use honeypot_client::{ServiceClient, ServiceEvent};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch;
use honeypot_view::points::{self as model, For, NoteForm, PictureWords, PointDraft};
use honeypot_view::quick_note::{
    self, ChoiceWords, Created, LostTask, Mode, ProjectRow, Spot, any_open, lost_task, offered,
};

mod demo;
mod kept;
mod task;

pub use demo::demo;

const WIDTH: f32 = 540.;
/// From the sides of a narrow screen.
const MARGIN: f32 = 16.;
/// Before the content gave its own height.
const HEIGHT: f32 = 230.;
/// How far down the screen the window opens.
const FROM_TOP: f32 = 0.18;
/// How long "Point 3 noted" stays.
const SAID: Duration = Duration::from_millis(1200);
const PUMP: Duration = Duration::from_millis(200);

/// Words not sent yet, kept when the window closes ([`kept`]: also when the app does).
#[derive(Clone)]
struct Draft {
    mode: Mode,
    task: Option<TaskId>,
    /// Who the words were written for.
    keep: For,
    /// Its project: picked by hand, or the one shown when the words were kept.
    spot: Option<Spot>,
    text: String,
    pictures: Vec<(String, Incoming)>,
}

#[derive(Default)]
struct Kept {
    window: Option<(AnyWindowHandle, WeakEntity<NoteWindow>)>,
    draft: Option<Draft>,
}

impl Global for Kept {}

/// What was made: said before the window closes.
enum Done {
    Point(SharedString),
    /// With files missing, the window stays.
    Task(Created),
}

pub struct NoteWindow {
    store: Store,
    events: Receiver<ServiceEvent>,
    mode: Mode,
    /// The human chose the mode or the task: what is read later no longer changes them.
    touched: bool,
    task: Option<TaskId>,
    /// No task was known yet: it is offered as soon as they are read.
    waiting: bool,
    keep: For,
    /// The project of a new task, when picked by hand.
    spot: Option<Spot>,
    field: Field,
    pick: Option<Pick>,
    /// The focus of the choice between a point and a task.
    switch: FocusHandle,
    busy: bool,
    done: Option<Done>,
    front: foreground::Front,
    keys: Option<Subscription>,
    /// When what is written was last kept on the disk.
    kept_at: Instant,
    /// They are being written there.
    writing: bool,
    /// The disk refused them.
    unsaved: bool,
}

impl Chooser for NoteWindow {
    fn pick(&self) -> Option<&Pick> {
        self.pick.as_ref()
    }

    fn pick_mut(&mut self) -> Option<&mut Pick> {
        self.pick.as_mut()
    }

    fn store(&self) -> &Store {
        &self.store
    }

    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        prefs::set_point_task(task.as_str());
        self.task = Some(task);
        self.pick = None;
        self.waiting = false;
        self.field.error = None;
        self.field.focus(window, cx);
        cx.notify();
    }

    fn projects(&self, query: &str) -> Option<Vec<ProjectRow>> {
        (self.mode == Mode::Task).then(|| quick_note::project_rows(&self.shelves(), query))
    }

    fn choose_project(&mut self, spot: Spot, window: &mut Window, cx: &mut Context<Self>) {
        self.spot = Some(spot);
        self.pick = None;
        self.field.error = None;
        self.field.focus(window, cx);
        cx.notify();
    }

    fn no_task(&self) -> SharedString {
        if any_open(&self.store.board) {
            honeypot_ui::i18n::tr("ui.points.none")
        } else {
            quick_note::words().no_task.into()
        }
    }
}

/// The tasks a point may go to without asking, the best first: the last one chosen for a point, the
/// last one opened, the pinned one.
fn wanted() -> [Option<String>; 3] {
    [prefs::point_task(), prefs::last_task(), prefs::point_pin()]
}

/// The key was pressed: opens the window, or brings back the one already there.
pub fn open(client: Arc<dyn ServiceClient>, cx: &mut App) {
    if let Some((handle, view)) = cx.default_global::<Kept>().window.clone() {
        let there = handle.update(cx, |_, window, cx| {
            foreground::take(window, cx);
            let _ = view.update(cx, |this, cx| this.focus(window, cx));
        });
        if there.is_ok() {
            return;
        }
    }
    let front = foreground::remember();
    let display = foreground::display(&front)
        .and_then(|id| cx.displays().into_iter().find(|d| d.id() == id))
        .or_else(|| cx.primary_display());
    let screen = display.as_ref().map_or_else(
        || Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))),
        |display| display.visible_bounds(),
    );
    let width = px(WIDTH).min(screen.size.width - px(2. * MARGIN));
    let origin = point(
        screen.origin.x + (screen.size.width - width) / 2.,
        screen.origin.y + screen.size.height * FROM_TOP,
    );
    let title = quick_note::words().window;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            origin,
            size(width, px(HEIGHT)),
        ))),
        titlebar: None,
        kind: WindowKind::PopUp,
        display_id: display.map(|display| display.id()),
        focus: !quiet::is_on(),
        is_resizable: false,
        is_minimizable: false,
        app_id: Some("honeypot".to_owned()),
        ..WindowOptions::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title(&title);
        cx.new(|cx| NoteWindow::new(client, front, window, cx))
    });
    match opened {
        Ok((handle, view)) => {
            cx.default_global::<Kept>().window = Some((handle, view.downgrade()));
            let closing = view.downgrade();
            let _ = handle.update(cx, |_, window, cx| {
                appearance::follow(window, cx);
                // Alt+F4 closes it as Escape does.
                window.on_window_should_close(cx, move |window, cx| {
                    let left = closing.update(cx, |this, cx| !this.busy && this.leave(window, cx));
                    left.unwrap_or(true)
                });
                foreground::take(window, cx);
                view.update(cx, |this, cx| this.focus(window, cx));
            });
        }
        Err(error) => eprintln!("honeypot-desktop: cannot open the note window: {error}"),
    }
}

impl NoteWindow {
    fn new(
        client: Arc<dyn ServiceClient>,
        front: foreground::Front,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events = client.subscribe();
        let store = Store::new(client);
        let draft = cx.default_global::<Kept>().draft.clone();
        let draft = draft.or_else(kept::last_run);
        let mode = quick_note::opening_mode(draft.as_ref().map(|d| d.mode), &store.board);
        let placeholder = placeholder(mode);
        let text = draft.as_ref().map_or("", |draft| draft.text.as_str());
        let save: field::Act<Self> = Self::save;
        let mut field = Field::new(text, &placeholder, (2, 10), save, window, cx);
        let touched = draft.is_some();
        let keep = draft.as_ref().map(|draft| draft.keep);
        let keep = quick_note::opening_reader(keep, prefs::note_private());
        let (task, spot, pictures) =
            draft.map_or((None, None, Vec::new()), |d| (d.task, d.spot, d.pictures));
        field.restore(pictures);
        // What was being written goes back to its task, or says that it cannot.
        let task = task.or_else(|| offered(&store.board, wanted()).map(|t| t.id.clone()));
        let waiting = store.board.is_empty();
        let pick = (mode == Mode::Point && task.is_none()).then(|| pick::open(window, cx));
        let ours = window.window_handle().window_id();
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() == ours {
                let _ = weak.update(cx, |this, cx| this.key(&event.keystroke, window, cx));
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(PUMP).await;
                let pumped = this.update_in(cx, |this, window, cx| this.pump(window, cx));
                if pumped.is_err() {
                    return;
                }
            }
        })
        .detach();
        Self {
            store,
            events,
            mode,
            touched,
            task,
            waiting,
            keep,
            spot,
            field,
            pick,
            switch: cx.focus_handle().tab_index(0).tab_stop(true),
            busy: false,
            done: None,
            front,
            keys: Some(keys),
            kept_at: Instant::now(),
            writing: false,
            unsaved: false,
        }
    }

    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pick.is_none() {
            self.field.focus(window, cx);
        }
        cx.notify();
    }

    /// Reads what the service said since.
    fn pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_words(cx);
        let mut changed = false;
        while let Ok(event) = self.events.try_recv() {
            changed |= matches!(event, ServiceEvent::Changed);
        }
        changed |= self.store.hear().changed;
        if !changed {
            return;
        }
        self.store.refresh();
        if self.waiting && !self.store.board.is_empty() {
            self.waiting = false;
            // Nothing was written or chosen: the window opens as if it had known.
            if !self.touched && self.field.is_empty(cx) && any_open(&self.store.board) {
                self.switch_mode(Mode::Point, window, cx);
                self.touched = false;
            }
            let found = offered(&self.store.board, wanted());
            let found = found.map(|task| task.id.clone());
            // Words kept have their task already.
            let free = self.mode == Mode::Point && self.task.is_none();
            if let Some(task) = found.filter(|_| free) {
                self.task = Some(task);
                self.pick = None;
                self.field.focus(window, cx);
            }
        }
        cx.notify();
    }

    /// The text and its pictures stay. The list of the other side closes; the side of the points
    /// with no task opens on its own.
    fn switch_mode(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.done.is_some() || self.mode == mode {
            return;
        }
        self.mode = mode;
        self.touched = true;
        self.field.error = None;
        self.pick = None;
        self.field.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder(mode), window, cx);
        });
        if mode == Mode::Point && self.task.is_none() {
            self.pick = Some(pick::open(window, cx));
        } else {
            self.field.focus(window, cx);
        }
        cx.notify();
    }

    fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let plain = !key.modifiers.modified();
        match key.key.as_str() {
            "escape" if plain => {
                // Leaves the list for the note, when there is a note to go back to.
                let behind = self.mode == Mode::Task || self.task.is_some();
                if behind && self.pick.take().is_some() {
                    self.field.focus(window, cx);
                    cx.notify();
                } else {
                    self.close(window, cx);
                }
            }
            "tab" if key.modifiers.control && !key.modifiers.alt => {
                self.switch_mode(self.mode.other(), window, cx);
            }
            // On the choice, the arrows change it and stay there.
            "left" | "right" | "up" | "down"
                if plain && self.switch.contains_focused(window, cx) =>
            {
                let mode = match key.key.as_str() {
                    "left" | "up" => Mode::Point,
                    _ => Mode::Task,
                };
                self.switch_mode(mode, window, cx);
                self.switch.focus(window, cx);
            }
            "up" | "down" if self.pick.is_some() => {
                pick::step(self, key.key == "up", cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    /// What was written and not sent.
    fn unsent(&self, cx: &App) -> Option<Draft> {
        let text = self.field.input.read(cx).value().to_string();
        let pictures = self.field.added();
        let written = !text.trim().is_empty() || !pictures.is_empty();
        (self.done.is_none() && written).then(|| Draft {
            mode: self.mode,
            task: self.task.clone(),
            keep: self.keep,
            spot: self.spot_to_keep(),
            text,
            pictures,
        })
    }

    /// Keeps what was not sent, and gives the keyboard back. `false`: the disk refused the words,
    /// which is said first. The next time the window closes.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.keep_now(cx) {
            return false;
        }
        let draft = self.unsent(cx);
        let kept = cx.default_global::<Kept>();
        kept.draft = draft;
        kept.window = None;
        self.keys = None;
        foreground::give_back(&self.front, window);
        true
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is on its way says first whether it went.
        if self.busy {
            return;
        }
        if self.leave(window, cx) {
            window.remove_window();
        }
    }

    /// Leaves the time to read what was made.
    fn close_soon(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAID).await;
            let _ = this.update_in(cx, |this, window, cx| this.close(window, cx));
        })
        .detach();
    }

    fn card(&self) -> Option<&BoardTask> {
        let id = self.task.as_ref()?;
        self.store.board.iter().find(|task| &task.id == id)
    }

    fn draft(&self, cx: &App) -> PointDraft {
        PointDraft {
            text: self.field.text(cx),
            place: None,
            keep: self.keep,
        }
    }

    /// Enter, or the button.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.done.is_some() || self.pick.is_some() {
            return;
        }
        match self.mode {
            Mode::Point => self.note_point(window, cx),
            Mode::Task => self.create_task(window, cx),
        }
    }

    fn note_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let card = self.card();
        let noting = match (self.draft(cx).ready(card), card) {
            (Ok(noting), Some(card)) => Ok((noting, card.id.clone(), project_of(card))),
            (Err(why), _) => Err(why),
            (Ok(_), None) => return,
        };
        // Said under the words.
        if lost_task(&self.store.board, self.task.as_ref()).is_some() {
            return;
        }
        let (noting, task, project) = match noting {
            Ok(ready) => ready,
            Err(why) => {
                self.field.error = Some(why.into());
                cx.notify();
                return;
            }
        };
        let written = self.field.written(cx);
        let client = Arc::clone(&self.store.at(&task).client);
        self.busy = true;
        self.field.leaves();
        let running = cx.background_executor().spawn(async move {
            field::store_note(client.as_ref(), (&project, &task), written, noting)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(done) => {
                        this.done = Some(Done::Point(done.text.into()));
                        Self::close_soon(window, cx);
                    }
                    Err(error) => this.field.comes_back(Some(error), window, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_button(&self, label: String, cx: &mut Context<Self>) -> Stateful<Div> {
        icon_button("point-close", AppIcon::Close, label, IconBtnKind::Ghost)
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
    }

    /// The choice between a point and a task, and the cross.
    fn head(&self, words: &ChoiceWords, close: String, cx: &mut Context<Self>) -> Div {
        let choices = [
            (Mode::Point, None, SharedString::from(words.point.clone())),
            (Mode::Task, None, SharedString::from(words.task.clone())),
        ];
        let switch = view_switch::segmented_with(
            "note-mode",
            self.mode,
            &choices,
            cx,
            |this: &mut Self, mode, window, cx| this.switch_mode(mode, window, cx),
        );
        let group = div()
            .id("note-mode")
            .track_focus(&self.switch)
            .focus_visible(theme::focus_ring)
            .rounded(theme::radius_small())
            .role(Role::Group)
            .aria_label(SharedString::from(words.group.clone()))
            .child(switch);
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(group)
            .child(row::meta(words.key.clone()))
            .child(div().flex_1())
            .child(self.close_button(close, cx))
    }

    /// The field, its pictures and why the words were not taken.
    fn words(
        &self,
        label: &str,
        picture: &PictureWords,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let weak = cx.weak_entity();
        // The pictures are pasted beside the words, as in the note of the app.
        let editor = self.field.editor(label).on_paste(move |item, window, app| {
            let files = description::incoming(item);
            if files.is_empty() {
                return false;
            }
            let weak = weak.clone();
            window.defer(app, move |_, app| {
                let _ = weak.update(app, |this: &mut Self, cx| {
                    this.field.receive(files);
                    cx.notify();
                });
            });
            true
        });
        let chips = self.field.chips(
            &Default::default(),
            picture,
            |this: &mut Self| Some(&mut this.field),
            None,
            cx,
        );
        // The service does not answer: said here, the words stay.
        let silent = self.store.read_error.as_ref().map(|problem| {
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::DANGER))
                .child(problem.text.clone())
        });
        let unsaved = self.unsaved && !self.field.is_empty(cx);
        let unsaved = unsaved.then(|| {
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::DANGER))
                .child(quick_note::words().unsaved)
        });
        let mut parts = vec![
            (self.field.frame_now())
                .min_h(px(70.))
                .child(editor)
                .into_any_element(),
        ];
        parts.extend(chips.map(IntoElement::into_any_element));
        parts.extend(self.field.refusal().map(IntoElement::into_any_element));
        parts.extend(unsaved.map(IntoElement::into_any_element));
        parts.extend(silent.map(IntoElement::into_any_element));
        parts
    }

    /// The task the point goes to; pressed, the list of the tasks.
    fn target(
        &self,
        form: &NoteForm,
        lost: Option<&LostTask>,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let title = match lost {
            Some(lost) => lost.ask.clone(),
            None => self.card()?.title.clone(),
        };
        let button = target_button("point-task", form.change_task.clone())
            .child(subtle_icon(AppIcon::Points))
            .child(row::meta(form.into.clone()))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(icon(AppIcon::UnfoldAll, ICON_SMALL));
        let button = with_tooltip(button, SharedString::from(form.change_task.clone()));
        Some(
            self.pressable(button)
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.busy {
                        return;
                    }
                    this.touched = true;
                    this.pick = Some(pick::open(window, cx));
                    cx.notify();
                })),
        )
    }

    fn point_body(&self, form: &NoteForm, cx: &mut Context<Self>) -> Div {
        let lost = lost_task(&self.store.board, self.task.as_ref());
        let choice =
            quick::keep_choice(form, self.busy, cx, |this: &mut Self, keep, window, cx| {
                this.keep = keep;
                this.field.focus(window, cx);
                cx.notify();
            });
        let save = button("point-save", form.save.clone(), BtnKind::Primary);
        let save = if self.busy || lost.is_some() || self.field.is_empty(cx) {
            disabled_primary(save)
        } else {
            save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .children(self.target(form, lost.as_ref(), cx))
            .children(self.words(&form.placeholder, &form.picture, cx))
            .children(lost.map(|lost| trouble_line(AppIcon::CircleAlert, lost.why)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(choice)
                    .child(div().flex_1())
                    .child(row::meta(form.save_key.clone()))
                    .child(save),
            )
            .child(row::meta(form.foot.clone()).flex_initial())
    }

    /// Not while the note is on its way: it goes where it was sent.
    fn pressable(&self, button: Stateful<Div>) -> Stateful<Div> {
        let button = button.role(Role::Button);
        if self.busy {
            return disabled(button);
        }
        focusable(button)
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }

    fn done_line(&self, done: &Done) -> Div {
        let (line, title, missing) = match done {
            Done::Point(said) => (
                said.clone(),
                self.card().map(|task| task.title.clone()),
                false,
            ),
            Done::Task(made) => (made.line.clone().into(), made.title.clone(), made.missing),
        };
        let (mark, color) = if missing {
            (AppIcon::Failure, theme::DANGER)
        } else {
            (AppIcon::Check, theme::SUCCESS)
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .py_2()
            .child(
                div()
                    .flex_none()
                    .text_color(c(color))
                    .child(icon(mark, ICON)),
            )
            .child(div().min_w_0().child(line))
            .children(title.map(|title| row::meta(title).flex_1().min_w_0().truncate()))
    }
}

/// What the empty field says.
fn placeholder(mode: Mode) -> String {
    match mode {
        Mode::Point => model::note_form(&PointDraft::default(), None).placeholder,
        Mode::Task => quick_note::words().placeholder,
    }
}

/// The frame of what the note goes to.
fn target_button(id: &'static str, label: String) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .w_full()
        .px_3()
        .py_1p5()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .aria_label(SharedString::from(label))
}

/// Why the note cannot leave as it is.
fn trouble_line(mark: AppIcon, why: String) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(mark, ICON_SMALL))
        .child(div().min_w_0().child(why))
}

fn subtle_icon(mark: AppIcon) -> Div {
    div()
        .flex_none()
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(mark, ICON_SMALL))
}

impl Render for NoteWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = model::note_form(&self.draft(cx), self.card());
        let words = quick_note::words();
        let card = div().flex().flex_col().gap_3().px(px(18.)).py_4();
        let card = match &self.done {
            // Files are missing: the window stays until it is closed.
            Some(done @ Done::Task(made)) if made.missing => card.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(self.done_line(done).flex_1().min_w_0())
                    .child(self.close_button(form.close.clone(), cx)),
            ),
            Some(done) => card.child(self.done_line(done)),
            None => {
                let card = card.child(self.head(&words, form.close.clone(), cx));
                match (&self.pick, self.mode) {
                    (Some(pick), _) => card.child(pick::render(self, pick, cx)),
                    (None, Mode::Point) => card.child(self.point_body(&form, cx)),
                    (None, Mode::Task) => card.child(self.task_body(&words, &form, cx)),
                }
            }
        };
        div()
            .id("note-window")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .font_family(theme::sans())
            .text_size(theme::text_body())
            .child(
                div()
                    .flex_none()
                    // The window is as high as what it shows.
                    .on_children_prepainted(|bounds, window, _| {
                        let Some(card) = bounds.first() else {
                            return;
                        };
                        let wanted = card.size.height + px(2.);
                        let now = window.viewport_size();
                        if (wanted - now.height).abs() > px(1.) {
                            window.resize(size(now.width, wanted));
                        }
                    })
                    .child(card),
            )
    }
}
