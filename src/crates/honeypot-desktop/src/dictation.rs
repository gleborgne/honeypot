//! Dictation: the person speaks, their words appear in a text field.
//!
//! `honeypot-listener`, a program next to this one, opens the microphone and runs the speech model
//! (see `honeypot_dictation`). It starts with the first dictation and stays in memory for a while,
//! so that the next one starts at once. This module holds what goes on; `field.rs` writes in the
//! field, `view.rs` draws the microphone buttons and the sign that the app listens.
//!
//! The microphone never stays open unseen: the sign shows while it is open, and the dictation
//! ends when its field leaves the screen.

mod field;
mod view;

use std::cell::Cell;
use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::AnyInputState;
use gpui_kit::*;
use honeypot_dictation::{Command, Event, Listener, ListenerSpec, PROGRAM, Problem, Spoken};

use crate::app::Shell;
use crate::{prefs, service_process};

pub use view::{beside, beside_in, button, large_button, named_button, sign};

/// How long the model stays in memory after the last dictation.
const KEEP: Duration = Duration::from_secs(5 * 60);

#[derive(Default)]
pub struct Dictation {
    engine: Option<Engine>,
    current: Option<Current>,
    /// The field to write in next, once the last words of the current one are written.
    next: Option<AnyInputState>,
    /// How loud the microphone is, from 0 to 1.
    level: f32,
    trouble: Option<Trouble>,
    /// Counts the programs started: the events of an older one are left alone.
    run: u64,
    /// Counts the dictations: the program stops when none came for a while.
    uses: u64,
}

/// The running program.
struct Engine {
    listener: Listener,
    spec: ListenerSpec,
    /// Its model is in memory.
    ready: bool,
}

struct Current {
    field: AnyInputState,
    spoken: Spoken,
    phase: Phase,
    /// The text of the field left: what is still to come is not written.
    left: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The model loads, then the microphone opens.
    Opening,
    Listening,
    /// The microphone is closed, the last words are being written.
    Ending,
}

/// Why nothing is written.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Trouble {
    NoModel,
    Failed(Problem, SharedString),
}

/// The field being written in, for the buttons: they are drawn without the shell at hand.
#[derive(Default)]
struct Target {
    field: Option<AnyInputState>,
    /// Its button was drawn since the last look.
    drawn: Cell<bool>,
}

impl Global for Target {}

/// The program that listens, next to this one.
pub fn program() -> PathBuf {
    let beside = std::env::current_exe().ok();
    let folder = beside.as_ref().and_then(|exe| exe.parent());
    folder.map_or_else(|| PROGRAM.into(), |folder| folder.join(PROGRAM))
}

/// Where the downloaded models are.
pub fn models_folder() -> Option<PathBuf> {
    service_process::data_layout().map(|layout| layout.root().join("models"))
}

/// What to start for the choices of the person. `None`: there is no model yet.
fn spec() -> Option<ListenerSpec> {
    let choice = prefs::dictation();
    let models = models_folder()?;
    Some(ListenerSpec::Listen {
        model: choice.in_use(&models)?.folder(&models),
        data: models.with_file_name("dictation"),
        device: choice.microphone,
    })
}

/// The name of a problem in the catalogs.
pub fn problem_key(problem: Problem) -> &'static str {
    match problem {
        Problem::NoMicrophone => "ui.dictation.problem.no_microphone",
        Problem::MicrophoneRefused => "ui.dictation.problem.refused",
        Problem::Microphone => "ui.dictation.problem.microphone",
        Problem::Model => "ui.dictation.problem.model",
        Problem::Network => "ui.dictation.problem.network",
        Problem::Corrupt => "ui.dictation.problem.corrupt",
        Problem::Disk => "ui.dictation.problem.disk",
        Problem::Program => "ui.dictation.problem.program",
        Problem::Crashed => "ui.dictation.problem.crashed",
    }
}

/// Starts writing in `field`, or stops when it is the one being written in.
pub fn toggle(
    shell: &mut Shell,
    field: AnyInputState,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let st = &mut shell.dictation;
    st.trouble = None;
    let phase = |c: &Current| (c.field == field, c.phase == Phase::Ending);
    match st.current.as_ref().map(phase) {
        Some((true, false)) => stop(shell),
        Some((_, ending)) => {
            // Its last words first: they would go in the other field.
            if !ending {
                stop(shell);
            }
            shell.dictation.next = Some(field);
        }
        None => begin(shell, field, window, cx),
    }
    cx.notify();
}

/// The same for the field that has the keyboard. `false`: none can be written in.
pub fn toggle_focused(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    let focused = window.focused_input(cx);
    match focused.filter(|field| field::accepts(field, cx)) {
        Some(field) => toggle(shell, field, window, cx),
        None if shell.dictation.current.is_some() => stop(shell),
        None => return false,
    }
    true
}

/// Esc: stops listening, or puts the trouble away. `false`: there was neither.
pub fn escape(shell: &mut Shell) -> bool {
    if shell.dictation.trouble.take().is_some() {
        return true;
    }
    let listens = |c: &Current| c.phase != Phase::Ending;
    let listens = shell.dictation.current.as_ref().is_some_and(listens);
    if listens {
        stop(shell);
    }
    listens
}

/// Closes the microphone. The last words are still written.
fn stop(shell: &mut Shell) {
    let st = &mut shell.dictation;
    st.next = None;
    if let (Some(engine), Some(current)) = (&st.engine, &mut st.current)
        && current.phase != Phase::Ending
    {
        engine.listener.send(Command::Stop);
        current.phase = Phase::Ending;
    }
}

/// The text of `field` is on its way: closes the microphone and writes nothing more there.
pub fn leave(shell: &mut Shell, field: &AnyInputState) {
    if let Some(current) = &mut shell.dictation.current
        && current.field == *field
    {
        current.left = true;
        stop(shell);
    }
}

/// Before each drawing: leaves the field when it is not on screen any more. A field shows its
/// button, or has the keyboard.
pub fn watch(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    let Some(current) = &shell.dictation.current else {
        return;
    };
    let field = current.field.clone();
    let drawn = cx.default_global::<Target>().drawn.take();
    if !drawn && !field.focus_handle(cx).is_focused(window) {
        leave(shell, &field);
    }
}

/// Stops the program: the model it reads goes away.
pub fn release(shell: &mut Shell, cx: &mut Context<Shell>) {
    let st = &mut shell.dictation;
    st.engine = None;
    st.next = None;
    st.run += 1;
    end(shell, cx);
}

fn end(shell: &mut Shell, cx: &mut Context<Shell>) {
    let ended = shell.dictation.current.take().map(|current| current.field);
    shell.dictation.level = 0.;
    // Another window may have begun its own.
    let target = cx.default_global::<Target>();
    if target.field == ended {
        *target = Target::default();
    }
}

fn begin(shell: &mut Shell, field: AnyInputState, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(spec) = spec() else {
        shell.dictation.trouble = Some(Trouble::NoModel);
        return;
    };
    // One microphone: another window that listens stops.
    for (_, other) in crate::task_windows::others(shell, cx) {
        other.update(cx, |other, _| stop(other));
    }
    let running = shell.dictation.engine.as_ref();
    if running.is_none_or(|engine| engine.spec != spec) {
        start(shell, spec, window, cx);
    }
    field.focus_handle(cx).focus(window, cx);
    *cx.default_global::<Target>() = Target {
        field: Some(field.clone()),
        drawn: Cell::new(true),
    };
    let st = &mut shell.dictation;
    st.uses += 1;
    st.level = 0.;
    st.current = Some(Current {
        field,
        spoken: Spoken::default(),
        phase: Phase::Opening,
        left: false,
    });
    if let Some(engine) = &st.engine {
        engine.listener.send(Command::Start);
    }
}

fn start(shell: &mut Shell, spec: ListenerSpec, window: &mut Window, cx: &mut Context<Shell>) {
    let (listener, mut events) = Listener::start(&program(), &spec);
    let st = &mut shell.dictation;
    st.run += 1;
    let run = st.run;
    st.engine = Some(Engine {
        listener,
        spec,
        ready: false,
    });
    cx.spawn_in(window, async move |this, cx| {
        while let Some(event) = events.recv().await {
            let heard = this.update_in(cx, |shell, window, cx| {
                if shell.dictation.run == run {
                    hear(shell, event, window, cx);
                }
            });
            if heard.is_err() {
                break;
            }
        }
    })
    .detach();
}

fn hear(shell: &mut Shell, event: Event, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.dictation;
    match event {
        Event::Ready => {
            if let Some(engine) = &mut st.engine {
                engine.ready = true;
            }
        }
        Event::Listening => {
            if let Some(current) = &mut st.current
                && current.phase == Phase::Opening
            {
                current.phase = Phase::Listening;
            }
        }
        Event::Level { value } => st.level = value,
        Event::Partial { segment, text } => write(shell, segment, &text, false, window, cx),
        Event::Final { segment, text } => write(shell, segment, &text, true, window, cx),
        Event::Stopped => {
            end(shell, cx);
            match shell.dictation.next.take() {
                Some(field) => begin(shell, field, window, cx),
                None => stop_later(shell, window, cx),
            }
        }
        Event::Error { problem, detail } => {
            let ready = st.engine.take().is_some_and(|engine| engine.ready);
            st.next = None;
            // Nobody waits for it: the next dictation starts another one.
            if st.current.is_some() {
                // A file that is not a model can end the program that reads it.
                let problem = match problem {
                    Problem::Crashed if !ready => Problem::Model,
                    problem => problem,
                };
                st.trouble = Some(Trouble::Failed(problem, detail.into()));
            }
            end(shell, cx);
        }
        Event::Devices { .. } | Event::Progress { .. } | Event::Downloaded => {}
    }
    cx.notify();
}

fn write(
    shell: &mut Shell,
    segment: u32,
    text: &str,
    done: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(current) = &mut shell.dictation.current
        && !current.left
    {
        let Current { field, spoken, .. } = current;
        let write = |field: &str, selection| spoken.write(segment, text, done, field, selection);
        field::write(field, write, window, cx);
    }
}

/// Gives the memory of the model back when no other dictation comes.
fn stop_later(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let uses = shell.dictation.uses;
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(KEEP).await;
        let _ = this.update(cx, |shell, cx| {
            if shell.dictation.uses == uses {
                release(shell, cx);
            }
        });
    })
    .detach();
}
