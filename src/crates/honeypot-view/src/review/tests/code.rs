use super::*;
use honeypot_core::FileClass;

fn block(shown: &Shown) -> [CodeBlock; 2] {
    shown.both(|review| code(review).unwrap())
}

fn labels(block: &CodeBlock) -> Vec<(&str, bool)> {
    let scopes = block.scopes.iter();
    scopes.map(|s| (s.label.as_str(), s.selected)).collect()
}

#[test]
fn the_code_of_a_request_is_what_changed_during_it() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let [fr, en] = block(&shown);
    assert_eq!(fr.title, "Point 14");
    assert_eq!(
        fr.summary.as_deref(),
        Some("2 fichiers changés pendant ce point, +18 −2")
    );
    assert_eq!(
        en.summary.as_deref(),
        Some("2 files changed during this point, +18 −2")
    );
    assert_eq!(fr.label, "Code changé pendant ce point");
    assert_eq!(fr.open.as_deref(), Some("Voir les 2 fichiers"));
    assert_eq!(labels(&fr), [("Ce point", true), ("Tout le code", false)]);
    let file = &fr.repos[0].files[0];
    assert_eq!(
        (file.name.as_str(), file.lines.as_str()),
        ("menu.tsx", "+6 −2")
    );
    assert_eq!(
        (fr.repos[0].name.as_ref(), fr.repos[0].more.as_ref()),
        (None, None)
    );
    assert!(fr.notes.is_empty() && fr.mixed.is_none());
    let Reads::Requests(repos) = &fr.reads else {
        panic!("{:?}", fr.reads);
    };
    assert_eq!(repos.len(), 1);
}

#[test]
fn a_file_is_seen_until_it_changes_again() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let key = block(&shown)[0].repos[0].files[0].key.clone();
    shown.writing.see(key);
    let seen = |shown: &Shown| block(shown)[0].repos[0].files[0].seen;
    assert!(seen(&shown));
    shown.guide.requests[2].repos[0].to = Some("another".into());
    assert!(!seen(&shown));

    shown.writing.select(Selected::Code(FileClass::Core));
    let key = block(&shown)[0].repos[0].files[0].key.clone();
    shown.writing.see(key);
    assert!(column(&shown.review()).rest.unwrap().rows[0].seen);
}

#[test]
fn mixed_changes_name_every_point() {
    let mut shown = Shown::new(MockGuide::Mixed);
    shown.select(14);
    let [fr, en] = block(&shown);
    assert_eq!(
        fr.mixed.as_deref(),
        Some("Changements mélangés : ce code est celui des points 12 et 14, faits en même temps.")
    );
    assert_eq!(
        en.mixed.as_deref(),
        Some("Mixed changes: this code is that of points 12 and 14, done at the same time.")
    );
}

#[test]
fn lost_code_is_said_and_no_other_diff_takes_its_place() {
    let mut shown = Shown::new(MockGuide::Gone);
    shown.select(14);
    let [fr, en] = block(&shown);
    assert_eq!(fr.notes, ["Le code d'alors n'est plus là."]);
    assert_eq!(en.notes, ["The code of that time is no longer there."]);
    assert_eq!((fr.summary, fr.open), (None, None));
    assert_eq!(fr.reads, Reads::Nothing);
}

#[test]
fn a_file_changed_by_hand_belongs_to_no_point() {
    let mut shown = Shown::new(MockGuide::Gone);
    shown.writing.select(Selected::Code(FileClass::Core));
    let [fr, en] = block(&shown);
    let file = &fr.repos[0].files[0];
    assert_eq!(file.by_hand.as_deref(), Some("changé à la main"));
    assert_eq!(
        fr.notes,
        ["1 fichier changé à la main : ces changements ne font partie d'aucun point."]
    );
    assert_eq!(
        en.notes,
        ["1 file changed by hand: these changes belong to no point."]
    );
}

#[test]
fn a_second_review_shows_what_moved_since_the_human_looked() {
    let mut shown = Shown::new(MockGuide::Again);
    let [fr, en] = block(&shown);
    assert_eq!(
        fr.summary.as_deref(),
        Some("2 fichiers changés depuis ta relecture, +18 −2")
    );
    assert_eq!(
        en.summary.as_deref(),
        Some("2 files changed since your review, +18 −2")
    );
    assert_eq!(labels(&fr)[0], ("Ce qui a bougé", true));
    // Found good, and touched since: only that part.
    shown.select(12);
    let [fr, _] = block(&shown);
    assert_eq!(
        fr.summary.as_deref(),
        Some("1 fichier changé depuis ton accord, +6 −2")
    );
    // Something may have moved, and nothing tells where: all of the request.
    shown.guide.requests[1].since_agreed = Some(Vec::new());
    let [fr, _] = block(&shown);
    assert_eq!(fr.notes.len(), 1);
    assert_eq!(fr.repos[0].files[0].lines, "+9 −3");
}

#[test]
fn a_part_of_the_code_reads_its_own_files() {
    let mut shown = Shown::new(MockGuide::WithoutPoints);
    let [fr, en] = block(&shown);
    assert_eq!(fr.title, "Cœur");
    assert_eq!(fr.summary.as_deref(), Some("4 fichiers, +142 −38"));
    assert_eq!(en.summary.as_deref(), Some("4 files, +142 −38"));
    assert_eq!(labels(&fr), [("Par partie", true), ("Tout le code", false)]);
    assert!(matches!(&fr.reads, Reads::Files(files) if files.len() == 4));
    shown.writing.whole = true;
    let [fr, _] = block(&shown);
    assert_eq!(
        (fr.title.as_str(), &fr.reads),
        ("Tout le code", &Reads::Run)
    );
}

#[test]
fn several_repositories_are_named_and_the_lost_one_too() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let request = &mut shown.guide.requests[2];
    let mut other = request.repos[0].clone();
    other.repo = "api".into();
    other.gone = true;
    request.repos.push(other);
    let [fr, _] = block(&shown);
    assert_eq!(fr.repos.len(), 1);
    assert!(fr.repos[0].name.is_some());
    assert_eq!(fr.notes, ["Le code d'alors n'est plus là dans api."]);
}

#[test]
fn a_request_without_an_answer_has_no_code() {
    let shown = Shown::new(MockGuide::Approve);
    let [fr, en] = block(&shown);
    assert_eq!(fr.notes, ["Aucun code pour ce point."]);
    assert_eq!(en.notes, ["No code for this point."]);
    assert_eq!(fr.reads, Reads::Nothing);
}
