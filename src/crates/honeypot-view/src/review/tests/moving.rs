use super::*;
use honeypot_core::FileClass;

fn at(point: u64) -> Option<Selected> {
    Some(Selected::Request(point))
}

#[test]
fn it_is_good_goes_to_the_next_one_to_review() {
    let mut shown = Shown::new(MockGuide::First);
    assert_eq!(shown.writing.selected, at(12));
    shown.good(12);
    assert_eq!(after_good(&shown.review(), 12), at(14));
    // From the last one, it goes back to the one left on the way.
    shown.select(16);
    shown.good(16);
    assert_eq!(after_good(&shown.review(), 16), at(14));
    shown.good(14);
    assert_eq!(after_good(&shown.review(), 14), None);
}

#[test]
fn the_arrows_go_through_the_requests_then_the_code() {
    let mut shown = Shown::new(MockGuide::Again);
    let walk = |shown: &mut Shown| {
        shown.writing.selected = None;
        let mut path = Vec::new();
        while let Some(next) = beside(&shown.review(), true) {
            path.push(next);
            shown.writing.select(next);
        }
        path
    };
    let all: Vec<_> = [14, 12, 16].map(Selected::Request).into();
    assert_eq!(walk(&mut shown), all);
    shown.writing.unfolded = true;
    assert_eq!(walk(&mut shown).last(), Some(&Selected::Request(11)));
    shown.select(14);
    assert_eq!(beside(&shown.review(), false), None);

    let mut shown = Shown::new(MockGuide::First);
    shown.select(16);
    let core = Some(Selected::Code(FileClass::Core));
    assert_eq!(beside(&shown.review(), true), core);
    shown.writing.selected = core;
    assert_eq!(beside(&shown.review(), false), at(16));
}

#[test]
fn a_review_without_any_point_opens_on_the_code() {
    let shown = Shown::new(MockGuide::WithoutPoints);
    assert_eq!(
        shown.writing.selected,
        Some(Selected::Code(FileClass::Core))
    );
    assert_eq!(opening(&shown.review()), shown.writing.selected);
    assert_eq!(progress(&shown.review()), None);
}

#[test]
fn the_phone_counts_the_requests() {
    let mut shown = Shown::new(MockGuide::First);
    shown.select(14);
    let [fr, en] = shown.both(|review| progress(review).unwrap());
    assert_eq!(fr.text, "demande 3 sur 4");
    assert_eq!(en.text, "request 3 of 4");
    assert_eq!((fr.at, fr.total), (3, 4));
    assert_eq!(fr.done, [true, false, false, false]);
    // What did not move is not counted.
    let mut shown = Shown::new(MockGuide::Again);
    let first = progress(&shown.review()).unwrap();
    assert_eq!((first.at, first.total), (1, 3));
    shown.select(11);
    assert_eq!(progress(&shown.review()), None);
}
