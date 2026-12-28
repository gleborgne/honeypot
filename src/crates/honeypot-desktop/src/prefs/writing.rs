//! The file of the choices. It is written whole beside the old one, then takes its place: a cut or a
//! full disk leaves the choices as they were. What could not be written is written with the next
//! choice, or by [`flush`].

use std::io;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use super::Prefs;

pub(super) struct State {
    pub prefs: Prefs,
    /// `None`: nothing is written (mock mode).
    pub path: Option<PathBuf>,
    pub loaded: bool,
    /// Goes up with each change; the one on the disk.
    changed: u64,
    written: u64,
}

impl State {
    fn new(path: Option<PathBuf>) -> Self {
        Self {
            prefs: Prefs::default(),
            path,
            loaded: false,
            changed: 0,
            written: 0,
        }
    }

    /// Something changed: the file is late.
    pub fn touch(&mut self) {
        self.changed += 1;
    }

    pub fn is_unwritten(&self) -> bool {
        self.path.is_some() && self.changed != self.written
    }
}

fn cell() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        let layout = crate::service_process::data_layout();
        let path = layout.map(|layout| layout.root().join("desktop-prefs.json"));
        Mutex::new(State::new(path))
    })
}

fn locked<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn state() -> MutexGuard<'static, State> {
    locked(cell())
}

pub(super) fn load(st: &mut State) {
    if st.loaded {
        return;
    }
    st.loaded = true;
    st.prefs = st
        .path
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    st.prefs.fold_finished_once();
}

/// Writes a choice that was just made.
pub(super) fn save(mut st: MutexGuard<'static, State>) {
    st.touch();
    drop(st);
    let _ = flush();
}

/// Reading progress can advance during paint. Keep at most one wakeup pending,
/// and use the same serialized writer as explicit saves and shutdown.
pub(super) fn save_progress(mut st: MutexGuard<'static, State>) {
    use std::sync::mpsc::{SyncSender, sync_channel};
    static WAKE: OnceLock<SyncSender<()>> = OnceLock::new();
    st.touch();
    if !st.is_unwritten() {
        return;
    }
    drop(st);
    let wake = WAKE.get_or_init(|| {
        let (send, receive) = sync_channel(1);
        std::thread::spawn(move || {
            while receive.recv().is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let _ = receive.try_recv();
                let _ = flush();
            }
        });
        send
    });
    let _ = wake.try_send(());
}

/// Writes what is not on the disk yet. It blocks.
pub fn flush() -> io::Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    write(cell(), &WRITING)
}

/// One writing at a time, each of the latest choices: an older one never lands on a newer one. The
/// choices can be read and changed meanwhile.
fn write(state: &Mutex<State>, writing: &Mutex<()>) -> io::Result<()> {
    let _turn = locked(writing);
    let (path, value, at) = {
        let st = locked(state);
        let Some(path) = st.path.clone().filter(|_| st.is_unwritten()) else {
            return Ok(());
        };
        (path, serde_json::to_value(&st.prefs)?, st.changed)
    };
    honeypot_store::write_json(&path, &value)?;
    locked(state).written = at;
    Ok(())
}

/// The mock only: a file that can never be written, inside a file.
pub fn write_nowhere() {
    state().path = std::env::current_exe().ok().map(|exe| exe.join("no.json"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, state: &Mutex<State>) {
        let mut st = locked(state);
        st.prefs.last_recipe = Some(name.into());
        st.touch();
    }

    #[test]
    fn what_was_refused_is_said_and_written_later() {
        let dir = tempfile::tempdir().unwrap();
        // A file stands where the folder should be.
        let folder = dir.path().join("data");
        std::fs::write(&folder, "").unwrap();
        let path = folder.join("prefs.json");
        let state = Mutex::new(State::new(Some(path.clone())));
        let writing = Mutex::new(());
        write(&state, &writing).unwrap();
        named("first", &state);
        assert!(write(&state, &writing).is_err());
        assert!(locked(&state).is_unwritten());
        std::fs::remove_file(&folder).unwrap();
        write(&state, &writing).unwrap();
        assert!(!locked(&state).is_unwritten());
        named("second", &state);
        write(&state, &writing).unwrap();
        let mut next = State::new(Some(path));
        load(&mut next);
        assert_eq!(next.prefs.last_recipe.as_deref(), Some("second"));
        // Nothing half written stays beside it.
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    }

    #[test]
    fn two_writings_at_once_leave_the_latest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs.json");
        let state = Mutex::new(State::new(Some(path.clone())));
        let writing = Mutex::new(());
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        locked(&state).prefs.drawer = None;
                        let mut st = locked(&state);
                        st.touch();
                        st.prefs.last_task = Some(st.changed.to_string());
                        drop(st);
                        write(&state, &writing).unwrap();
                    }
                });
            }
        });
        let mut next = State::new(Some(path));
        load(&mut next);
        assert_eq!(next.prefs.last_task.as_deref(), Some("80"));
        assert!(!locked(&state).is_unwritten());
    }
}
