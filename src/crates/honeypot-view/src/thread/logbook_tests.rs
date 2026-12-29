use honeypot_client::places::{ChangedFile, FileChange, PlaceGit, PlaceKind, TaskPlace};
use honeypot_core::batch::{BatchDocument, BatchItems, BatchOutcome};
use honeypot_core::projection::FileCount;
use honeypot_core::{Actor, DocumentKind, ExecutionStatus};
use serde_json::json;

use super::sample::{Open, answer, asked, at, batch, document, note, noted, of_plan};
use super::*;
use crate::board::tests::sample::{agent, ago, failed, files, passed, said};

fn view(open: &Open) -> [LogbookView; 2] {
    open.both(logbook)
}

fn last(open: &Open) -> [BatchCard; 2] {
    view(open).map(|view| view.cards.last().cloned().expect("a card"))
}

/// "Done: a / b", one line for each row.
fn rows(card: &BatchCard) -> Vec<String> {
    let line = |l: &RowLine| {
        let more = [&l.answer, &l.when].into_iter().flatten();
        let parts = std::iter::once(&l.text).chain(more);
        parts.cloned().collect::<Vec<_>>().join(" > ")
    };
    let of = |row: &CardRow| {
        let lines: Vec<_> = row.lines.iter().map(line).collect();
        format!("{}: {}", row.label, lines.join(" / "))
    };
    card.rows.iter().map(of).collect()
}

fn facts(card: &BatchCard) -> Vec<&str> {
    card.facts.iter().map(|f| f.text.as_str()).collect()
}

fn succeeded() -> Open {
    Open::idle(ExecutionStatus::Succeeded)
}

#[test]
fn a_noted_batch_says_what_is_done_left_and_to_decide() {
    let text = note(
        &["The menu opens."],
        &["The icons."],
        &["Which icons?"],
        "It waits.",
    );
    let open = Open::idle(ExecutionStatus::Paused).batches([
        noted(
            batch(2, "Look", 200, 190),
            Actor::Concierge,
            note(&["Seen."], &[], &[], "Old."),
        ),
        noted(
            batch(3, "\nrun option A\nand say it", 138, 96),
            Actor::Concierge,
            text,
        ),
    ]);
    let [fr, en] = last(&open);
    assert_eq!(fr.title, "Lot 3 : run option A");
    assert_eq!(en.title, "Batch 3: run option A");
    assert_eq!(fr.when, format!("42 min, fini {}", at(96)));
    assert_eq!(
        rows(&fr),
        [
            "Fait: The menu opens.",
            "Reste: The icons.",
            "À décider: Which icons?",
            "Maintenant: It waits."
        ]
    );
    assert_eq!(
        rows(&en)[1..3],
        ["Left: The icons.", "To decide: Which icons?"]
    );
    assert_eq!(fr.author, "Écrit par le concierge");
    assert_eq!(en.author, "Written by the concierge");
    let folded = fr.folded.unwrap();
    assert_eq!(
        (folded.text.as_str(), folded.author),
        ("The menu opens.", None)
    );
    assert!(fr.open && fr.stopped.is_none() && fr.tools.confirm_redo.is_none());
    // Of an older batch, folded: it has no "now" any more.
    let [view, _] = view(&open);
    assert!(!view.cards[0].open);
    assert_eq!(rows(&view.cards[0]), ["Fait: Seen."]);
    let index: Vec<_> = view.index.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(index, ["2. Look", "3. Run option A"]);
}

#[test]
fn a_correction_of_the_human_is_not_erased_without_a_word() {
    let mine = noted(
        batch(1, "Do it", 60, 40),
        Actor::Human,
        note(&["Mine."], &[], &[], ""),
    );
    let mut open = Open::running().batches([mine]);
    let [fr, en] = last(&open);
    assert_eq!(fr.author, format!("Corrigé par toi, {}", at(40)));
    assert!(en.author.starts_with("Corrected by you"));
    let confirm = fr.tools.confirm_redo.expect("a confirmation");
    assert_eq!(confirm.text, "Refaire effacera ta correction.");
    assert_eq!(confirm.keep, "Garder la mienne");
    // Nobody can write it again now: nothing to confirm either.
    open.logbook.note_unavailable = Some("budget".into());
    let [fr, _] = last(&open);
    assert_eq!((fr.tools.redo, fr.tools.confirm_redo), (None, None));
}

#[test]
fn without_a_concierge_the_facts_and_the_words_of_the_agent_remain() {
    let mut entry = batch(1, "Do it", 60, 40);
    let message = said("It works.\nAll of it.", 40);
    entry.last_words = Some(message.clone());
    entry.facts.files = Some(files(4, true));
    let mut open = succeeded().batches([entry]);
    open.logbook.note_unavailable = Some("off".into());
    let [fr, en] = view(&open);
    // Turned off by the person: nothing to say about it.
    assert_eq!(fr.unavailable, None);
    let (fr, en) = (&fr.cards[0], &en.cards[0]);
    assert_eq!(rows(fr), ["Dev dit: « It works.\nAll of it. »"]);
    assert_eq!(rows(en), ["Dev says: “It works.\nAll of it.”"]);
    let (author, at) = fr.rows[0].source.as_ref().unwrap();
    assert_eq!(author.execution, message.execution);
    assert_eq!(author.agent, message.agent);
    assert_eq!(*at, message.at);
    assert_eq!(fr.author, "Observé par HoneyPot");
    assert_eq!(facts(fr), ["4 fichiers dans ce lot"]);
    assert_eq!(fr.tools.redo, None);
    assert_eq!(fr.tools.write, "Écrire la fiche");
    let folded = fr.folded.clone().unwrap();
    assert_eq!(folded.text, "« It works. »");
    assert!(folded.author.unwrap().contains("Dev"));
}

#[test]
fn a_spent_budget_says_why_nothing_is_written() {
    let mut open = succeeded().batches([batch(1, "Do it", 60, 40)]);
    open.logbook.note_unavailable = Some("budget".into());
    let [fr, en] = view(&open).map(|v| v.unavailable.expect("a reason"));
    assert!(!fr.is_empty() && fr != en);
}

#[test]
fn a_card_being_written_cannot_be_written_again() {
    let entry = batch(1, "Do it", 60, 40);
    let mut open = succeeded().batches([entry.clone()]);
    open.logbook.writing = vec![entry.batch];
    let [fr, en] = last(&open);
    assert_eq!(fr.writing.as_deref(), Some("Le concierge écrit la fiche…"));
    assert!(en.writing.is_some());
    assert_eq!(fr.tools.redo, None);
    // Nothing at all is known of it: no row, no folded line.
    assert_eq!((fr.rows.len(), fr.folded), (0, None));
}

#[test]
fn an_interrupted_batch_says_why() {
    let cut = || {
        let mut entry = batch(1, "Do it", 60, 40);
        entry.outcome = BatchOutcome::Interrupted;
        entry
    };
    let stopped = |open: Open| last(&open).map(|card| card.stopped.expect("why"));
    let of = |status| stopped(Open::idle(status).batches([cut()]));
    let [fr, en] = of(ExecutionStatus::PausedQuota);
    assert_eq!(fr, "Arrêté avant la fin : le crédit est épuisé.");
    assert!(en.starts_with("Stopped before the end"));
    assert_eq!(
        of(ExecutionStatus::Paused)[0],
        "Arrêté avant la fin : la tâche est en pause."
    );
    assert_eq!(of(ExecutionStatus::Running)[0], "Arrêté avant la fin.");
    // What its run said comes first.
    let ended = json!({ "kind": "run_ended", "execution": "x-1", "status": "failed",
        "reason": "the disk is full" });
    let open = Open::idle(ExecutionStatus::Failed).batches([cut()]);
    let [fr, _] = stopped(open.says(40, ended));
    assert_eq!(fr, "Arrêté avant la fin : the disk is full.");
    // But for a stop of the service: these words are for developers.
    let ended = json!({ "kind": "run_ended", "execution": "x-1", "status": "interrupted",
        "reason": "the service stopped during the execution" });
    let open = Open::idle(ExecutionStatus::Interrupted).batches([cut()]);
    let [fr, _] = stopped(open.says(40, ended));
    assert_eq!(
        fr,
        "Arrêté avant la fin : HoneyPot s'est arrêté pendant le travail."
    );
    let [fr, _] = last(&Open::idle(ExecutionStatus::Paused).batches([cut()]));
    assert_eq!(fr.when, format!("20 min, arrêté {}", at(40)));
    // The state of today is not the reason of an older batch.
    let two = [cut(), batch(2, "Again", 30, 20)];
    let [view, _] = view(&Open::idle(ExecutionStatus::PausedQuota).batches(two));
    assert_eq!(
        view.cards[0].stopped.as_deref(),
        Some("Arrêté avant la fin.")
    );
}

#[test]
fn each_fact_says_what_it_opens() {
    let mut entry = batch(1, "Do it", 60, 40);
    entry.facts.files = Some(files(1, false));
    entry.facts.tests = Some(passed(12, 41));
    entry.facts.documents = vec![BatchDocument {
        name: "plan".into(),
        version: 3,
        kind: DocumentKind::Plan,
        title: "Menu plan".into(),
    }];
    entry.facts.points = vec![9, 12, 14];
    entry.facts.items = vec![BatchItems {
        document: "plan".into(),
        count: 2,
    }];
    let id = entry.batch.clone();
    let mut open = succeeded().batches([entry]);
    open.documents = vec![document("plan", "Menu plan", 3)];
    let [fr, en] = last(&open);
    assert_eq!(
        facts(&fr)[2..],
        [
            "Menu plan, version 3",
            "Points 9, 12 et 14",
            "2 points traités dans « Menu plan »"
        ]
    );
    assert_eq!(facts(&en)[3], "Points 9, 12 and 14");
    assert_eq!(facts(&fr)[0], "Au moins 1 fichier dans ce lot");
    assert!(facts(&fr)[1].ends_with("à la fin"), "{:?}", facts(&fr));
    let opens: Vec<_> = fr.facts.iter().map(|f| f.opens.clone()).collect();
    assert_eq!(opens[0], Some(Opens::BatchFiles(id)));
    assert_eq!(opens[1], None);
    let plan = Opens::Document {
        name: "plan".into(),
        version: 3,
    };
    assert_eq!(opens[2], Some(plan));
    assert_eq!(opens[3], Some(Opens::Points(vec![9, 12, 14])));
    // Something changed after the tests: they are not those of the end.
    let mut stale = failed(2, 12, 45);
    stale.changes_since = 2;
    open.logbook.entries[0].facts.tests = Some(stale);
    let [fr, _] = last(&open);
    assert!(!facts(&fr)[1].contains("à la fin"));
}

#[test]
fn the_files_of_a_batch_are_named_and_found_in_their_place() {
    let mut entry = batch(1, "Fix the menu", 60, 40);
    let at = entry.ended_at;
    entry.facts.files = Some(FileCount {
        count: 5,
        exact: false,
        at,
    });
    let paths = ["src/a.ts", "C:\\w\\app\\src\\b.ts", "c.ts", "d.ts", "e.ts"];
    entry.facts.paths = paths.map(str::to_owned).to_vec();
    let id = entry.batch.clone();
    let [fr, _] = last(&succeeded().batches([entry]));
    let named = [
        "Au moins 5 fichiers dans ce lot",
        "a.ts",
        "b.ts",
        "c.ts",
        "d.ts",
    ];
    assert_eq!(facts(&fr), named);
    assert_eq!(fr.facts[0].opens, Some(Opens::BatchFiles(id)));
    assert_eq!(fr.facts[2].opens, Some(Opens::File(paths[1].to_owned())));

    let place = |id: &str, path: &str, changed: &str| TaskPlace {
        id: id.into(),
        kind: PlaceKind::Worktree,
        name: id.into(),
        project: None,
        path: path.into(),
        git: Some(PlaceGit {
            files: vec![ChangedFile {
                path: changed.into(),
                change: FileChange::Modified,
                added: 1,
                removed: 0,
            }],
            ..Default::default()
        }),
    };
    let two = [
        place("one", "C:/w/site", "x.ts"),
        place("two", "C:/w/app", "src/a.ts"),
    ];
    let found = |places: &[TaskPlace], path: &str| file_in(places, path);
    let at = |place: &str, path: &str| Some((place.to_owned(), path.to_owned()));
    assert_eq!(found(&two, paths[1]), at("two", "src/b.ts"));
    assert_eq!(found(&two, "src/a.ts"), at("two", "src/a.ts"));
    assert_eq!(found(&two, "c.ts"), None);
    assert_eq!(found(&two[..1], "c.ts"), at("one", "c.ts"));
    assert_eq!(found(&two[..1], "D:/other/c.ts"), None);
    // Both changed a file of this name: nothing says which one the agent meant.
    let both_changed = [
        place("one", "C:/w/site", "src/a.ts"),
        place("two", "C:/w/app", "src/a.ts"),
    ];
    assert_eq!(found(&both_changed, "src/a.ts"), None);
    assert_eq!(found(&both_changed, paths[1]), at("two", "src/b.ts"));
    // A copy inside the folder of the project.
    let inside = [
        place("project", "C:/w", "x.ts"),
        place("copy", "C:/w/app", "x.ts"),
    ];
    assert_eq!(found(&inside, paths[1]), at("copy", "src/b.ts"));
}

#[test]
fn an_answered_question_is_not_to_decide_any_more() {
    let text = note(&["Seen."], &[], &["keep the old menu", "Which icons?"], "");
    let mut open = Open::idle(ExecutionStatus::Paused).batches([noted(
        batch(1, "Do it", 60, 30),
        Actor::Concierge,
        text,
    )]);
    open.questions = vec![of_plan(asked(Some(answer("delivered", false))))];
    let [fr, en] = last(&open);
    assert_eq!(rows(&fr)[1], "À décider: Which icons?");
    let when = at(10);
    assert_eq!(
        rows(&fr)[2],
        format!("Répondu: keep the old menu > No > dit {when}")
    );
    assert!(rows(&en)[2].starts_with("Answered: "));
    // Taken back: it is to decide again.
    open.questions = vec![of_plan(asked(Some(answer("removed", true))))];
    let [fr, _] = last(&open);
    assert_eq!(rows(&fr)[1], "À décider: keep the old menu / Which icons?");
}

#[test]
fn a_finished_task_has_nothing_left() {
    let done = || {
        noted(
            batch(1, "Do it", 60, 40),
            Actor::Concierge,
            note(&["All."], &[], &[], ""),
        )
    };
    let [fr, en] = last(&succeeded().batches([done()]));
    assert_eq!(rows(&fr), ["Fait: All.", "Reste: Rien."]);
    assert_eq!(rows(&en)[1], "Left: Nothing.");
    // Not over: nobody said that nothing is left.
    let [fr, _] = last(&Open::idle(ExecutionStatus::Paused).batches([done()]));
    assert_eq!(rows(&fr), ["Fait: All."]);
}

#[test]
fn the_batch_in_progress_says_who_does_what() {
    let first = batch(3, "Do it", 60, 40);
    let message = json!({ "kind": "message", "from": { "by": "human" }, "delivered": true,
        "text": "screen reader\nplease" });
    let mut open = Open::running().batches([first]).says(50, message.clone());
    let current = |open: &Open| view(open).map(|v| v.current.expect("a batch"));
    // Only what came after the last batch starts this one.
    let [fr, _] = current(&open);
    assert!(fr.text.starts_with("Lot 4 en cours. Dev "), "{}", fr.text);
    assert_eq!(fr.asked, None);
    open = open.says(6, message);
    let [fr, en] = current(&open);
    assert!(
        fr.text.starts_with("Lot 4 en cours, 6 min. Dev "),
        "{}",
        fr.text
    );
    assert!(
        en.text.starts_with("Batch 4 in progress, 6 min. Dev "),
        "{}",
        en.text
    );
    assert!(fr.turns && fr.text.ends_with('.'));
    let index = view(&open)[0].index.last().cloned().unwrap();
    assert_eq!(
        (index.batch, index.text.as_str()),
        (None, "4. Screen reader")
    );
    // Two at work: a count, no name.
    open.one.task.agents = 2;
    open.one.glance().agents.push(agent("qa", "QA"));
    let [fr, _] = current(&open);
    assert!(
        fr.text.contains('2') && !fr.text.contains("Dev"),
        "{}",
        fr.text
    );
    // Nobody knows whether it goes on.
    open.cut = Some(ago(2));
    let [fr, _] = current(&open);
    assert!(!fr.turns);
    assert_eq!(fr.text, format!("Lot 4 en cours {}.", at(2)));
}

#[test]
fn nobody_at_work_and_no_batch_is_no_logbook() {
    assert!(succeeded().on(logbook).is_empty());
    let first = Open::running().on(logbook);
    assert_eq!((first.cards.len(), first.current.unwrap().number), (0, 1));
}

#[test]
fn the_older_batches_are_counted() {
    let mut open = succeeded().batches([batch(4, "Do it", 60, 40)]);
    open.logbook.more = 3;
    let [fr, en] = view(&open).map(|v| v.more.unwrap());
    assert_eq!(fr, "3 lots plus anciens ne sont pas affichés.");
    assert!(en.starts_with("3 older batches"));
}

// ------------------------------------------------------------ the correction

#[test]
fn a_correction_keeps_the_questions_as_they_were_asked() {
    let text = note(
        &["A.", "B."],
        &[],
        &["Keep the old menu?", "Which icons?"],
        "Now.",
    );
    let entry = noted(batch(1, "Do it", 60, 30), Actor::Concierge, text.clone());
    let mut open = succeeded().batches([entry.clone()]);
    open.documents = vec![document("plan", "Menu plan", 2)];
    open.questions = vec![of_plan(asked(None))];
    let [fr, en] = open.both(|page| NoteDraft::of(&entry, page));
    assert_eq!(fr.done, "A.\nB.");
    assert_eq!(
        fr.decide[0].why,
        "Question de Dev : son texte ne change pas"
    );
    assert_eq!(fr.decide[1].why, "Question posée : son texte ne change pas");
    assert_ne!(fr.decide[0].why, en.decide[0].why);
    assert_eq!(fr.note(), Ok(text));
    assert!(!fr.changed(&entry));
    let edited = NoteDraft {
        done: "\n  C. \n\n".into(),
        now: String::new(),
        ..fr
    };
    assert!(edited.changed(&entry));
    let saved = edited.note().unwrap();
    assert_eq!(
        (saved.done, saved.now.as_deref()),
        (vec!["C.".into()], Some("C."))
    );
    assert_eq!(saved.decide.len(), 2);
}

#[test]
fn a_correction_that_cannot_be_saved_says_what_to_change() {
    let fault = |draft: NoteDraft| draft.note().unwrap_err();
    let words = |fault: NoteFault| crate::board::tests::sample::both(|| fault.words());
    let empty = fault(NoteDraft::default());
    assert_eq!(empty, NoteFault::Empty);
    assert_eq!(
        words(empty),
        ["Écris au moins une ligne.", "Write at least one line."]
    );
    let long = fault(NoteDraft {
        left: "x\n".repeat(21),
        ..NoteDraft::default()
    });
    assert_eq!(long.part(), NotePart::Left);
    assert_eq!(words(long)[0], "20 lignes au plus.");
    let two = fault(NoteDraft {
        now: "a\nb".into(),
        ..NoteDraft::default()
    });
    assert_eq!(words(two)[0], "Une seule ligne ici.");
    let wide = fault(NoteDraft {
        done: "é".repeat(501),
        ..NoteDraft::default()
    });
    assert_eq!(wide, NoteFault::LineTooLong(NotePart::Done));
    assert!(words(wide)[0].contains("500"));
    let of = |part: NotePart| crate::board::tests::sample::both(|| part.label());
    assert_eq!(of(NotePart::Done), ["Fait", "Done"]);
}

#[test]
fn a_card_stands_where_its_batch_ended() {
    let message = json!({ "kind": "message", "from": { "by": "human" }, "delivered": true,
        "text": "go on" });
    let open = Open::running()
        .batches([batch(1, "Do it", 60, 40), batch(2, "Go on", 30, 10)])
        .says(61, message.clone())
        .says(30, message.clone())
        .says(6, message);
    let shape = |only: bool| {
        open.on(|page| {
            let said = blocks(page.thread, page.runs, page.scene.now);
            let lines = timeline(page, said, only).into_iter();
            let of = |line| match line {
                Line::Block(_) => "said".to_owned(),
                Line::Batch(at) => format!("card {at}"),
            };
            lines.map(of).collect::<Vec<_>>()
        })
    };
    assert_eq!(shape(false), ["said", "card 0", "said", "card 1", "said"]);
    assert_eq!(shape(true), ["card 0", "card 1"]);
}
