use super::*;
use honeypot_core::FileClass;

/// The number, the title, the word and the mark of each request.
fn rows(shown: &Shown) -> [Vec<(u32, String, bool)>; 2] {
    shown.both(|review| {
        let rows = column(review).requests.unwrap().rows.into_iter();
        rows.map(|row| (row.number, row.word, row.selected))
            .collect()
    })
}

fn count(shown: &Shown) -> [String; 2] {
    shown.both(|review| column(review).requests.unwrap().count)
}

fn row(number: u32, word: &str, selected: bool) -> (u32, String, bool) {
    (number, word.to_owned(), selected)
}

#[test]
fn the_first_review_opens_on_the_first_request_to_review() {
    let shown = Shown::new(MockGuide::First);
    let [fr, en] = rows(&shown);
    assert_eq!(
        fr,
        [
            row(11, "vérifié", false),
            row(12, "à vérifier", true),
            row(14, "à vérifier", false),
            row(16, "à vérifier", false),
        ]
    );
    assert_eq!(en[0], row(11, "reviewed", false));
    assert_eq!(en[1], row(12, "to review", true));
    assert_eq!(count(&shown), ["1 vue sur 4", "1 of 4 looked at"]);
    let words = shown.both(|review| {
        let column = column(review);
        (column.subtitle, column.requests.unwrap().title)
    });
    assert_eq!(
        words[0],
        ("HoneyPot, relecture".into(), "Tes demandes".into())
    );
    assert_eq!(
        words[1],
        ("HoneyPot, review".into(), "Your requests".into())
    );
}

#[test]
fn the_batch_shows_its_text_its_facts_and_what_the_agent_thinks() {
    let shown = Shown::new(MockGuide::First);
    let [fr, en] = shown.both(|review| column(review).batch.unwrap());
    assert_eq!(
        (fr.title.as_str(), fr.took.as_str()),
        ("Bilan du lot 4", "28 min")
    );
    assert_eq!(
        fr.text,
        ["Le menu s'ouvre et se ferme au doigt, au clavier et avec le lecteur d'écran."]
    );
    assert_eq!(fr.author, "Écrit par le concierge");
    let facts = |batch: &BatchBlock| -> Vec<String> {
        batch.facts.iter().map(|fact| fact.text.clone()).collect()
    };
    assert_eq!(
        facts(&fr),
        [
            "9 fichiers",
            "214 tests réussis, après la dernière modification"
        ]
    );
    assert_eq!(
        facts(&en),
        ["9 files", "214 tests passed, after the last change"]
    );
    let reviewer = fr.reviewer.unwrap();
    assert_eq!(reviewer.text, "Relecteur : aucun défaut grave.");
    assert_eq!(reviewer.open, "Lire son avis");
    assert_eq!(en.title, "Report of batch 4");
    assert_eq!(en.reviewer.unwrap().text, "Relecteur: no serious fault.");
}

#[test]
fn the_rest_of_the_code_is_sorted_by_class() {
    let shown = Shown::new(MockGuide::First);
    let [fr, en] = shown.both(|review| column(review).rest.unwrap());
    assert_eq!(
        (fr.title.as_str(), fr.count.as_str()),
        ("Le reste du code", "5 fichiers")
    );
    assert_eq!(fr.parts, "Cœur, tests, générés");
    let lines = |rest: &RestList| -> Vec<(String, String)> {
        let rows = rest.rows.iter();
        rows.map(|r| (r.label.clone(), r.count.clone())).collect()
    };
    let line = |label: &str, count: &str| (label.to_owned(), count.to_owned());
    assert_eq!(
        lines(&fr),
        [
            line("Cœur", "1 fichier"),
            line("Tests", "2 fichiers"),
            line("Générés", "2 fichiers")
        ]
    );
    assert_eq!(
        lines(&en),
        [
            line("Core", "1 file"),
            line("Tests", "2 files"),
            line("Generated", "2 files")
        ]
    );
}

#[test]
fn the_criteria_carry_the_opinion_of_the_agent_and_say_so() {
    let shown = Shown::new(MockGuide::First);
    let [fr, en] = shown.both(|review| column(review).criteria.unwrap());
    assert_eq!(fr.count, "3 sur 3 remplis, selon Relecteur");
    assert_eq!(en.count, "3 of 3 met, according to Relecteur");
    assert_eq!(fr.rows[0].said, "Rempli, selon Relecteur");
    assert_eq!(
        fr.rows[0].points,
        Some(("Points 11 et 14".to_owned(), vec![11, 14]))
    );
    assert_eq!(en.rows[1].points.as_ref().unwrap().0, "Point 12");
}

#[test]
fn a_criterion_nobody_looked_at_is_to_review() {
    let mut shown = Shown::new(MockGuide::First);
    for criterion in &mut shown.guide.criteria {
        criterion.verdict = None;
    }
    let [fr, en] = shown.both(|review| column(review).criteria.unwrap());
    assert_eq!(fr.rows[0].passed, None);
    assert_eq!(fr.rows[0].said, "À vérifier : aucun agent ne l'a regardé");
    assert_eq!(en.count, "To review: no agent looked at it");
}

#[test]
fn a_request_to_do_again_counts_as_looked_at() {
    let shown = Shown::new(MockGuide::Redo);
    assert_eq!(count(&shown), ["2 vues sur 4", "2 of 4 looked at"]);
    assert!(rows(&shown)[0].contains(&row(14, "à refaire", false)));
    assert!(rows(&shown)[1].contains(&row(14, "to do again", false)));
}

#[test]
fn a_request_no_agent_answered_is_to_resume() {
    let shown = Shown::new(MockGuide::Approve);
    assert_eq!(
        count(&shown),
        ["3 vérifiées, 1 à reprendre", "3 reviewed, 1 to resume"]
    );
    // Nothing is left to review: the one that stands open is on the screen.
    assert!(rows(&shown)[0].contains(&row(16, "à reprendre", true)));
}

#[test]
fn a_second_review_puts_what_came_back_first_and_folds_what_did_not_move() {
    let mut shown = Shown::new(MockGuide::Again);
    assert_eq!(
        count(&shown),
        ["3 à vérifier, 1 inchangée", "3 to review, 1 unchanged"]
    );
    let [fr, en] = shown.both(column);
    assert_eq!(fr.subtitle, "HoneyPot, deuxième relecture");
    assert_eq!(en.subtitle, "HoneyPot, second review");
    // Everything of this pass belongs to the requests.
    assert_eq!(fr.rest, None);
    let requests = fr.requests.unwrap();
    let numbers: Vec<u32> = requests.rows.iter().map(|row| row.number).collect();
    assert_eq!(numbers, [14, 12, 16]);
    assert_eq!(
        requests.rows[1].moved.as_deref(),
        Some("a changé depuis ton accord")
    );
    assert_eq!(requests.rows[0].moved, None);
    let folded = requests.folded.unwrap();
    assert_eq!(folded.text, "1 inchangée depuis ton accord");
    assert_eq!((folded.numbers.as_str(), folded.open), ("11", false));
    assert_eq!(
        en.requests.unwrap().folded.unwrap().text,
        "1 unchanged since you agreed"
    );
    shown.writing.unfolded = true;
    assert!(
        column(&shown.review())
            .requests
            .unwrap()
            .folded
            .unwrap()
            .open
    );
}

#[test]
fn a_review_without_any_point_is_the_batch_and_the_code() {
    let shown = Shown::new(MockGuide::WithoutPoints);
    let [fr, en] = shown.both(column);
    assert_eq!(fr.requests, None);
    assert!(fr.batch.is_some());
    let rest = fr.rest.unwrap();
    assert_eq!(
        (rest.title.as_str(), rest.count.as_str()),
        ("Le code", "9 fichiers")
    );
    assert_eq!(rest.rows[0].count, "4 fichiers");
    assert!(rest.rows[0].selected);
    assert_eq!(en.rest.unwrap().title, "The code");
    assert_eq!(fr.criteria.unwrap().rows[0].points, None);
}

#[test]
fn a_file_changed_by_hand_is_said_on_its_class() {
    let shown = Shown::new(MockGuide::Gone);
    let [fr, en] = shown.both(|review| column(review).rest.unwrap().rows.remove(0));
    assert_eq!(fr.class, FileClass::Core);
    assert_eq!(fr.by_hand.as_deref(), Some("1 fichier changé à la main"));
    assert_eq!(en.by_hand.as_deref(), Some("1 file changed by hand"));
}

#[test]
fn what_cannot_be_listed_is_said() {
    let mut shown = Shown::new(MockGuide::Again);
    shown.guide.rest_gone = true;
    let [fr, en] = shown.both(|review| column(review).rest.unwrap().note.unwrap());
    assert!(fr.starts_with("Le code du début n'est plus là"), "{fr}");
    assert!(en.starts_with("The code of the start"), "{en}");
}

#[test]
fn reading_counts_judgements_independently_of_the_selected_row() {
    let mut shown = Shown::new(MockGuide::First);
    shown.writing.selected = None;
    let [fr, en] = shown.both(|review| column(review).requests.unwrap().reading.unwrap());
    assert_eq!((fr.looked, fr.total), (1, 4));
    assert_eq!(fr.label, "1 vue sur 4");
    assert_eq!(fr.detail, "3 à vérifier");
    assert_eq!(en.label, "1 of 4 looked at");
    for id in [12, 14, 16] {
        shown.good(id);
    }
    let full = column(&shown.review()).requests.unwrap().reading.unwrap();
    assert_eq!((full.looked, full.total), (4, 4));
    assert!(
        column(&Shown::new(MockGuide::WithoutPoints).review())
            .requests
            .is_none()
    );
}
