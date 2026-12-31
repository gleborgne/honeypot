use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::board::tests::sample::{One, both, noon};

fn held(ctrl: bool, meta: bool, alt: bool, shift: bool) -> Held {
    Held {
        ctrl,
        meta,
        alt,
        shift,
    }
}

fn ctrl_alt(key: &str) -> Combo {
    Combo::from_press(held(true, false, true, false), key).unwrap()
}

fn task(id: &str) -> BoardTask {
    let mut task = One::running().task;
    task.id = id.into();
    task
}

#[test]
fn a_note_opens_on_the_last_task_while_work_goes_on_there() {
    let mut tasks = [task("a"), task("b")];
    let id = |found: Option<&BoardTask>| found.map(|task| task.id.to_string());
    let offered = |tasks: &[BoardTask], last: Option<&str>, pin: Option<&str>| {
        id(super::offered(
            tasks,
            [last, pin].map(|id| id.map(Into::into)),
        ))
    };
    let last = offered(&tasks, Some("b"), Some("a"));
    assert_eq!(last.as_deref(), Some("b"));
    assert_eq!(offered(&tasks, None, Some("a")).as_deref(), Some("a"));
    assert_eq!(offered(&tasks, None, None), None);
    assert_eq!(offered(&tasks, Some("gone"), None), None);
    tasks[1].closed_at = Some(noon());
    let closed = offered(&tasks, Some("b"), Some("a"));
    assert_eq!(closed.as_deref(), Some("a"));
    tasks[0].column = honeypot_core::KanbanColumn::Done;
    assert_eq!(offered(&tasks, Some("b"), Some("a")), None);
}

#[test]
fn a_note_does_not_open_on_a_task_already_in_the_main_branch() {
    let mut landed = One::running().idle(honeypot_core::ExecutionStatus::WaitingReview);
    landed.task.id = "a".into();
    let wanted = || [Some("a".to_owned())];
    assert!(super::offered(std::slice::from_ref(&landed.task), wanted()).is_some());
    landed.glance().landed = Some("main".into());
    assert!(super::offered(std::slice::from_ref(&landed.task), wanted()).is_none());
}

#[test]
fn keys_need_two_modifiers_or_a_function_key() {
    let ok = |held, key| Combo::from_press(held, key).map(|c| c.name());
    let ctrl = held(true, false, false, false);
    assert_eq!(ok(ctrl, "k"), Err(Refusal::NeedsModifiers));
    assert_eq!(ok(Held::default(), "k"), Err(Refusal::NeedsModifiers));
    assert_eq!(ok(Held::default(), "f8"), Ok("F8".into()));
    assert_eq!(ok(ctrl, "f12"), Ok("Ctrl+F12".into()));
    let shifted = held(true, false, false, true);
    assert_eq!(ok(shifted, "space"), Ok("Ctrl+Shift+Space".into()));
    let meta = held(false, true, false, true);
    assert_eq!(ok(meta, "7"), Ok("Cmd+Shift+7".into()));
    for key in ["enter", "escape", "up", "f13", "é", ";", ""] {
        assert_eq!(ok(shifted, key), Err(Refusal::Key), "{key}");
    }
}

#[test]
fn alt_n_and_alt_f4_are_never_taken() {
    let alt = held(false, false, true, false);
    assert_eq!(Combo::from_press(alt, "n"), Err(Refusal::AltN));
    assert_eq!(Combo::from_press(alt, "f4"), Err(Refusal::System));
    // With more keys, N is free.
    assert_eq!(ctrl_alt("n").name(), "Ctrl+Alt+N");
}

#[test]
fn the_stored_name_reads_back_and_the_label_names_the_meta_key() {
    let combo = Combo::from_press(held(false, true, false, true), "space").unwrap();
    assert_eq!(Combo::parse(&combo.name()), Some(combo));
    let [fr, en] = both(|| combo.label(false));
    assert_eq!((&*fr, &*en), ("Win+Shift+Espace", "Win+Shift+Space"));
    assert_eq!(both(|| combo.label(true))[1], "Cmd+Shift+Space");
    assert_eq!(Combo::parse(""), None);
    assert_eq!(Combo::parse("Alt+N"), None);
}

/// What was asked of the system, and the keys another program has.
#[derive(Default)]
struct Asked {
    held: Vec<Combo>,
    taken: Vec<Combo>,
}

struct Fake(Rc<RefCell<Asked>>);

impl KeyRegistry for Fake {
    fn register(&mut self, combo: Combo) -> Result<(), SystemRefusal> {
        let mut asked = self.0.borrow_mut();
        if asked.taken.contains(&combo) {
            return Err(SystemRefusal::Taken);
        }
        asked.held.push(combo);
        Ok(())
    }

    fn unregister(&mut self, combo: Combo) {
        self.0.borrow_mut().held.retain(|held| *held != combo);
    }
}

fn with_fake(saved: Option<Combo>, taken: Vec<Combo>) -> (GlobalShortcut, Rc<RefCell<Asked>>) {
    let asked = Rc::new(RefCell::new(Asked {
        held: Vec::new(),
        taken,
    }));
    let registry = Box::new(Fake(Rc::clone(&asked)));
    (GlobalShortcut::new(Some(registry), saved), asked)
}

#[test]
fn a_new_shortcut_replaces_the_old_one_only_when_the_system_gives_it() {
    let (first, second, other) = (ctrl_alt("k"), ctrl_alt("j"), ctrl_alt("u"));
    let (mut shortcut, asked) = with_fake(None, vec![other]);
    assert!(!shortcut.is_active() && asked.borrow().held.is_empty());
    assert_eq!(shortcut.change(first, false), Ok(()));
    assert_eq!(shortcut.change(first, false), Ok(()));
    assert_eq!(asked.borrow().held, [first]);
    let refused = shortcut.change(other, false).unwrap_err();
    assert_eq!(
        refused,
        Refusal::Taken {
            keys: "Ctrl+Alt+U".into(),
            kept: Some("Ctrl+Alt+K".into())
        }
    );
    assert_eq!(
        (shortcut.saved(), shortcut.is_active()),
        (Some(first), true)
    );
    assert_eq!(asked.borrow().held, [first]);
    assert_eq!(shortcut.change(second, false), Ok(()));
    assert_eq!(asked.borrow().held, [second]);
    shortcut.disable();
    assert_eq!(shortcut.saved(), None);
    assert!(asked.borrow().held.is_empty());
}

#[test]
fn keys_taken_at_start_stay_saved_and_are_let_go_at_quit() {
    let combo = ctrl_alt("k");
    let (shortcut, _) = with_fake(Some(combo), vec![combo]);
    assert_eq!(
        (shortcut.saved(), shortcut.is_active()),
        (Some(combo), false)
    );
    let (mut shortcut, asked) = with_fake(Some(combo), Vec::new());
    assert!(shortcut.is_active());
    shortcut.release();
    assert!(asked.borrow().held.is_empty());
    assert_eq!(
        (shortcut.saved(), shortcut.is_active()),
        (Some(combo), false)
    );
}

#[test]
fn the_setting_says_where_the_shortcut_stands() {
    let combo = ctrl_alt("k");
    let note = |shortcut: &GlobalShortcut, recording, refused: Option<&Refusal>| {
        both(|| setting(shortcut, recording, refused, false))
    };
    let (off, _) = with_fake(None, Vec::new());
    let [fr, en] = note(&off, false, None);
    assert_eq!(fr.title, "Noter depuis n'importe où");
    assert_eq!(en.title, "Note a point from anywhere");
    assert_eq!((&*fr.value, &*en.value), ("Désactivé", "Disabled"));
    assert_eq!((fr.note, fr.can_disable, fr.enabled), (None, false, true));
    let [fr, _] = note(&off, true, None);
    assert!(fr.recording && fr.note.unwrap().1.starts_with("Il faut"));
    let (on, _) = with_fake(Some(combo), Vec::new());
    let [fr, en] = note(&on, false, None);
    assert_eq!((&*fr.value, fr.can_disable), ("Ctrl+Alt+K", true));
    assert_eq!(fr.note.unwrap().0, Tone::Plain);
    assert!(en.note.unwrap().1.contains("hidden"));
    let (lost, _) = with_fake(Some(combo), vec![combo]);
    let [fr, _] = note(&lost, false, None);
    assert_eq!(fr.note.unwrap().0, Tone::Warning);
    let none = GlobalShortcut::new(None, Some(combo));
    let [fr, en] = note(&none, false, None);
    assert_eq!((fr.enabled, fr.can_disable), (false, false));
    assert_eq!(&*en.value, "Disabled");
    assert!(fr.note.unwrap().1.contains("Ce système"));
}

#[test]
fn every_refusal_has_a_sentence_in_both_languages() {
    let taken = |kept: Option<&str>| Refusal::Taken {
        keys: "Ctrl+Alt+K".into(),
        kept: kept.map(str::to_owned),
    };
    let all = [
        Refusal::NeedsModifiers,
        Refusal::AltN,
        Refusal::Key,
        Refusal::System,
        Refusal::TypesACharacter,
        Refusal::InApp("Ajouter un point".into()),
        taken(None),
        taken(Some("Ctrl+Alt+J")),
        Refusal::Failed("error 5".into()),
        Refusal::Unavailable,
    ];
    for refused in all {
        let [fr, en] = both(|| refusal_text(&refused));
        assert!(
            !fr.starts_with("ui.") && !en.starts_with("ui."),
            "{fr} / {en}"
        );
        assert_ne!(fr, en);
        assert!(!fr.contains("%{"), "{fr}");
    }
    let [fr, _] = both(|| refusal_text(&taken(Some("Ctrl+Alt+J"))));
    assert_eq!(
        fr,
        "Un autre programme utilise déjà Ctrl+Alt+K. Ctrl+Alt+J reste en place."
    );
}
