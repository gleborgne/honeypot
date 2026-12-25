//! "Note a point from anywhere": the small window the shortcut opens over the program in front.
//! Its field, its task search and its saving are those of the note of the app.

use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::field::{self, Field};
use super::pick::{self, Chooser, Pick};
use super::{quick, row};
use crate::screens::close_task::project_of;
use crate::store::Store;
use crate::{appearance, foreground, prefs, quiet};
use honeypot_client::board::BoardTask;
use honeypot_client::{ServiceClient, ServiceEvent};
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, For, NoteForm, PointDraft};
use honeypot_view::quick_note::offered;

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

/// Words not noted yet, kept when the window closes.
#[derive(Clone)]
struct Draft {
    task: Option<TaskId>,
    text: String,
}

#[derive(Default)]
struct Kept {
    window: Option<(AnyWindowHandle, WeakEntity<NoteWindow>)>,
    draft: Option<Draft>,
}

impl Global for Kept {}

pub struct NoteWindow {
    store: Store,
    events: Receiver<ServiceEvent>,
    task: Option<TaskId>,
    /// No task was known yet: it is offered as soon as they are read.
    waiting: bool,
    keep: For,
    field: Field,
    pick: Option<Pick>,
    busy: bool,
    /// The point is in: said before the window closes.
    done: Option<SharedString>,
    front: foreground::Front,
    keys: Option<Subscription>,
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

    fn last(&self) -> Option<&TaskId> {
        self.task.as_ref()
    }

    fn choose(&mut self, task: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.task = Some(task);
        self.pick = None;
        self.waiting = false;
        self.field.error = None;
        self.field.focus(window, cx);
        cx.notify();
    }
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
    let title = model::note_form(&PointDraft::default(), None).quick_title;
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
                    let _ = closing.update(cx, |this, cx| this.leave(window, cx));
                    true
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
        let words = model::note_form(&PointDraft::default(), None);
        let text = draft.as_ref().map_or("", |draft| draft.text.as_str());
        let save: field::Act<Self> = Self::save;
        let field = Field::new(text, &words.placeholder, (2, 10), save, window, cx);
        let last = prefs::last_task();
        let pin = prefs::point_pin();
        // What was being written goes back to its task.
        let kept = draft.and_then(|draft| draft.task).filter(|task| {
            let mut all = store.board.iter();
            all.any(|t| &t.id == task && t.closed_at.is_none())
        });
        let task = kept.or_else(|| {
            offered(&store.board, last.as_deref(), pin.as_deref()).map(|t| t.id.clone())
        });
        let waiting = store.board.is_empty();
        let pick = task.is_none().then(|| pick::open(window, cx));
        let keep = if prefs::note_private() {
            For::Me
        } else {
            For::Task
        };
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
            task,
            waiting,
            keep,
            field,
            pick,
            busy: false,
            done: None,
            front,
            keys: Some(keys),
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
            let (last, pin) = (prefs::last_task(), prefs::point_pin());
            let found = offered(&self.store.board, last.as_deref(), pin.as_deref());
            if let Some(task) = found.map(|task| task.id.clone()) {
                self.choose(task, window, cx);
            }
        }
        cx.notify();
    }

    fn key(&mut self, key: &Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        match key.key.as_str() {
            "escape" if !key.modifiers.modified() => {
                // Leaves the list of the tasks for the note, when one is already chosen.
                if self.task.is_some() && self.pick.take().is_some() {
                    self.field.focus(window, cx);
                    cx.notify();
                } else if !self.busy {
                    self.close(window, cx);
                }
            }
            "up" | "down" if self.pick.is_some() => {
                pick::step(self, key.key == "up", cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    /// Keeps what was not noted, and gives the keyboard back.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let written = self.field.written(cx).text;
        let draft = (self.done.is_none() && !written.trim().is_empty()).then(|| Draft {
            task: self.task.clone(),
            text: written,
        });
        let kept = cx.default_global::<Kept>();
        kept.draft = draft;
        kept.window = None;
        self.keys = None;
        foreground::give_back(&self.front, window);
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx);
        window.remove_window();
    }

    fn card(&self) -> Option<&BoardTask> {
        let id = self.task.as_ref()?;
        self.store.board.iter().find(|task| &task.id == id)
    }

    fn draft(&self, cx: &App) -> PointDraft {
        PointDraft {
            text: self.field.written(cx).text,
            place: None,
            keep: self.keep,
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.done.is_some() || self.pick.is_some() {
            return;
        }
        let card = self.card();
        let noting = match (self.draft(cx).ready(card), card) {
            (Ok(noting), Some(card)) => Ok((noting, card.id.clone(), project_of(card))),
            (Err(why), _) => Err(why),
            (Ok(_), None) => return,
        };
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
        self.field.error = None;
        let running = cx.background_executor().spawn(async move {
            field::store_note(client.as_ref(), (&project, &task), written, noting)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let said = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(done) => this.done = Some(done.text.into()),
                    Err(error) => this.field.error = Some(error),
                }
                cx.notify();
                this.done.is_some()
            });
            if !matches!(said, Ok(true)) {
                return;
            }
            cx.background_executor().timer(SAID).await;
            let _ = this.update_in(cx, |this, window, cx| this.close(window, cx));
        })
        .detach();
        cx.notify();
    }

    fn head(&self, form: &NoteForm, cx: &mut Context<Self>) -> Div {
        let close = icon_button(
            "point-close",
            AppIcon::Close,
            form.close.clone(),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::BOLD)
                    .child(form.quick_title.clone()),
            )
            .child(close)
    }

    /// The task the point goes to; pressed, the list of the tasks.
    fn target(&self, form: &NoteForm, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let title = self.card()?.title.clone();
        let button = div()
            .id("point-task")
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .px_3()
            .py_1p5()
            .rounded(theme::radius())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(SharedString::from(form.change_task.clone()))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .child(
                div()
                    .flex_none()
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(icon(AppIcon::Points, ICON_SMALL)),
            )
            .child(row::meta(form.into.clone()))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(icon(AppIcon::UnfoldAll, ICON_SMALL));
        let button = with_tooltip(button, SharedString::from(form.change_task.clone()));
        Some(
            focusable(button).on_click(cx.listener(|this, _, window, cx| {
                this.pick = Some(pick::open(window, cx));
                cx.notify();
            })),
        )
    }

    fn body(&self, form: &NoteForm, cx: &mut Context<Self>) -> Div {
        let body = div().flex().flex_col().gap_3();
        if let Some(said) = &self.done {
            let title = self.card().map(|task| task.title.clone());
            return body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_2()
                    .child(
                        div()
                            .text_color(c(theme::SUCCESS))
                            .child(icon(AppIcon::Check, ICON)),
                    )
                    .child(said.clone())
                    .children(title.map(|title| row::meta(title).min_w_0().truncate())),
            );
        }
        // The service does not answer: said here, the words stay.
        let silent = self.store.read_error.as_ref().map(|problem| {
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::DANGER))
                .child(problem.text.clone())
        });
        if let Some(pick) = &self.pick {
            return body.child(pick::render(self, pick, cx)).children(silent);
        }
        let choice = quick::keep_choice(form, cx, |this: &mut Self, keep, window, cx| {
            this.keep = keep;
            this.field.focus(window, cx);
            cx.notify();
        });
        let save = button("point-save", form.save.clone(), BtnKind::Primary);
        let save = if self.busy || self.field.is_empty(cx) {
            disabled_primary(save)
        } else {
            save.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
        };
        body.children(self.target(form, cx))
            .child(
                Field::frame()
                    .min_h(px(70.))
                    .child(self.field.editor(&form.placeholder)),
            )
            .children(self.field.refusal())
            .children(silent)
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
}

impl Render for NoteWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let form = model::note_form(&self.draft(cx), self.card());
        let card = div()
            .flex()
            .flex_col()
            .gap_3()
            .px(px(18.))
            .py_4()
            .child(self.head(&form, cx))
            .child(self.body(&form, cx));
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

/// `--screen quick-note…`: the window in a state. The mock only.
pub fn demo(client: Arc<dyn ServiceClient>, name: &str, cx: &mut App) {
    let long = honeypot_i18n::current_locale() == "en";
    let text = if long {
        "The save button stays grey after an error: I have to reload the page."
    } else {
        "Le bouton Enregistrer reste grisé après une erreur : il faut recharger la page."
    };
    open(client, cx);
    let Some((handle, view)) = cx.default_global::<Kept>().window.clone() else {
        return;
    };
    let name = name.to_owned();
    let _ = handle.update(cx, |_, window, cx| {
        let _ = view.update(cx, |this, cx| {
            if name != "quick-note-pick" && this.task.is_none() {
                let first = this.store.board.iter().find(|t| t.closed_at.is_none());
                if let Some(task) = first.map(|t| t.id.clone()) {
                    this.choose(task, window, cx);
                }
            }
            if name != "quick-note-empty" {
                this.field.input.update(cx, |input, cx| {
                    input.set_value(text, window, cx);
                });
            }
            this.keep = if name == "quick-note-mine" {
                For::Me
            } else {
                For::Task
            };
            match name.as_str() {
                "quick-note-pick" => this.pick = Some(pick::open(window, cx)),
                "quick-note-failed" => {
                    let away =
                        honeypot_client::ClientError::Unavailable("http://127.0.0.1:8123".into());
                    this.field.error = Some(away.to_string().into());
                }
                "quick-note-done" => {
                    let point = honeypot_core::PrivatePoint {
                        id: "quick".into(),
                        at: jiff::Timestamp::now(),
                        text: text.into(),
                        place: None,
                    };
                    this.done = Some(model::noted_private(&point).text.into());
                }
                _ => {}
            }
            cx.notify();
        });
    });
}
