//! Context of the synchronous cache lookup. Workers receive only the queue order
//! and the optional timing identifier, never the UI context.
use super::*;
use std::cell::Cell;

thread_local! {
    static LOOKUP: Cell<(bool, Option<u64>)> = const { Cell::new((true, None)) };
}

/// Mark a recent transcript read as focused or secondary, even through a trait object.
pub fn with_thread_priority<T>(focused: bool, opening: Option<u64>, read: impl FnOnce() -> T) -> T {
    struct Restore((bool, Option<u64>));
    impl Drop for Restore {
        fn drop(&mut self) {
            LOOKUP.set(self.0);
        }
    }
    let _reset = Restore(LOOKUP.replace((focused, opening)));
    read()
}

impl State {
    pub(super) fn schedule(&mut self, key: Key, new: bool) {
        if matches!(key, Key::Recent(..)) {
            let (focused, opening) = LOOKUP.get();
            if new && let Some(id) = opening {
                self.timed.insert(key.clone(), (id, Instant::now()));
            }
            // Promote a waiting read without duplicating an in-flight one.
            if focused && (new || self.queue.contains(&key)) {
                self.queue.retain(|other| other != &key);
                self.queue.push_front(key);
                return;
            }
        }
        if new {
            self.queue.push_back(key);
        }
    }
}
