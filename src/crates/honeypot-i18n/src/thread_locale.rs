//! A language for one thread only: the service answers a French phone while the PC reads
//! English.

use std::cell::Cell;
use std::marker::PhantomData;

thread_local! {
    static HERE: Cell<Option<&'static str>> = const { Cell::new(None) };
}

pub(crate) fn here() -> Option<&'static str> {
    HERE.with(Cell::get)
}

/// While it lives, this thread speaks its language, whatever [`crate::set_locale`] says.
/// Dropping it (a panic drops it too) gives the thread its previous language back.
#[must_use = "the thread gets its language back when this is dropped"]
pub struct ThreadLocale {
    before: Option<&'static str>,
    /// It belongs to its thread.
    _not_send: PhantomData<*const ()>,
}

/// Speaks `tag` on the current thread until the guard is dropped. An unsupported tag gives
/// English, like [`crate::set_locale`].
pub fn use_locale_here(tag: &str) -> ThreadLocale {
    let wanted = crate::normalize_locale(tag);
    let locale = crate::catalog::LOCALES
        .into_iter()
        .find(|l| Some(*l) == wanted.as_deref())
        .unwrap_or(crate::DEFAULT_LOCALE);
    ThreadLocale {
        before: HERE.with(|here| here.replace(Some(locale))),
        _not_send: PhantomData,
    }
}

impl Drop for ThreadLocale {
    fn drop(&mut self) {
        HERE.with(|here| here.set(self.before));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{current_locale, tr};

    #[test]
    fn the_language_of_the_thread_wins_and_goes_away() {
        let before = current_locale();
        {
            let _fr = use_locale_here("fr-FR");
            assert_eq!(tr("config.severity.error"), "erreur");
            {
                let _en = use_locale_here("en");
                assert_eq!(tr("config.severity.error"), "error");
            }
            assert_eq!(current_locale(), "fr");
        }
        assert_eq!(here(), None);
        assert_eq!(current_locale(), before);
    }

    #[test]
    fn other_threads_keep_the_global_language() {
        let _fr = use_locale_here("fr");
        let there = std::thread::spawn(here).join().expect("thread");
        assert_eq!(there, None);
    }

    #[test]
    fn a_panic_gives_the_language_back() {
        let caught = std::panic::catch_unwind(|| {
            let _fr = use_locale_here("fr");
            panic!("on purpose");
        });
        assert!(caught.is_err());
        assert_eq!(here(), None);
    }

    #[test]
    fn the_texts_of_a_block_lose_its_name() {
        let fr = crate::texts_under("fr", "config.severity");
        assert_eq!(fr.get("error").map(String::as_str), Some("erreur"));
        assert!(crate::texts_under("fr", "config.sever").is_empty());
        assert_eq!(
            crate::texts_under("de", "config.severity"),
            crate::texts_under("en", "config.severity")
        );
    }
}
