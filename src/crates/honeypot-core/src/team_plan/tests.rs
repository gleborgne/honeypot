use super::*;
use crate::{Actor, DocumentKind, ItemSpec, ItemStatus};
use jiff::Timestamp;

fn at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

/// `id | waits for | files`, separated by spaces.
fn items(lines: &[&str]) -> Vec<ItemRecord> {
    let words = |text: &str| text.split_whitespace().map(str::to_owned).collect();
    let item = |line: &&str| {
        let mut cut = line.split('|');
        let mut next = || cut.next().unwrap_or_default().trim();
        let id = next().to_owned();
        let spec = ItemSpec {
            title: format!("Do {id}"),
            id,
            severity: None,
            waits_for: words(next()),
            files: words(next()),
        };
        ItemRecord::new(&spec, at())
    };
    lines.iter().map(item).collect()
}

fn parts(items: &[ItemRecord]) -> Vec<TeamPart> {
    super::parts(items).unwrap()
}

fn overlap(a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (Pattern::new(a), Pattern::new(b)) else {
        return false;
    };
    a.meets(&b, &Budget::new(MAX_STEPS)).unwrap()
}

fn ids(parts: &[TeamPart]) -> Vec<String> {
    let of = |p: &TeamPart| {
        let ids: Vec<&str> = p.items.iter().map(|i| &*i.id).collect();
        ids.join("+")
    };
    parts.iter().map(of).collect()
}

fn cut(lines: &[&str]) -> Vec<String> {
    ids(&parts(&items(lines)))
}

fn plan(items: Vec<ItemRecord>) -> DocumentRecord {
    DocumentRecord {
        kind: DocumentKind::Plan,
        title: "Plan".into(),
        summary: String::new(),
        version: 1,
        author: Actor::Human,
        updated_by: Actor::Human,
        created_at: at(),
        updated_at: at(),
        items,
        added: 0,
        versions: Vec::new(),
        questions: Vec::new(),
        tries: Vec::new(),
    }
}

#[test]
fn items_that_share_nothing_are_parts_of_their_own() {
    let found = parts(&items(&["A||a.rs", "B||b.rs b.css", "C|A|c.rs"]));
    assert_eq!(ids(&found), ["A+C", "B"]);
    assert_eq!(found[0].files, ["a.rs", "c.rs"]);
    assert_eq!(found[0].title, "Do A");
    let numbers: Vec<u32> = found[0].items.iter().map(|i| i.number).collect();
    assert_eq!(numbers, [1, 3]);
}

#[test]
fn a_chain_of_waits_is_one_part_whatever_its_order() {
    assert_eq!(cut(&["A|B|a", "B|C|b", "C||c", "D||d"]), ["A+B+C", "D"]);
    // Two groups that end up waiting for the same item.
    assert_eq!(cut(&["A||a", "B||b", "C|A B|c", "D||d"]), ["A+B+C", "D"]);
}

#[test]
fn a_circle_is_one_part_and_ends() {
    assert_eq!(cut(&["A|B|a", "B|C|b", "C|A|c", "D|D|d"]), ["A+B+C", "D"]);
}

#[test]
fn an_unknown_id_links_nothing_and_the_case_does_not_matter() {
    assert_eq!(cut(&["A|Z9|a", "B|a|b", "C||c"]), ["A+B", "C"]);
}

#[test]
fn two_parts_that_aim_at_one_file_are_one() {
    assert_eq!(
        cut(&["A||src/App.tsx", "B||src/app.tsx b", "C||c"]),
        ["A+B", "C"]
    );
    // One file aimed by two parts that already hold others.
    let lines = ["A||a", "B|A|x.rs", "C||c", "D|C|./x.rs", "E||e"];
    assert_eq!(cut(&lines), ["A+B+C+D", "E"]);
}

#[test]
fn what_is_handled_links_nothing() {
    let mut list = items(&["A||a x", "B|A|b x", "C|A|c"]);
    assert_eq!(ids(&parts(&list)), ["A+B+C"]);
    for status in [ItemStatus::Done, ItemStatus::Verified, ItemStatus::Dropped] {
        list[0].status = status;
        assert_eq!(ids(&parts(&list)), ["B", "C"]);
    }
    list[0].status = ItemStatus::Doing;
    assert_eq!(ids(&parts(&list)), ["A+B+C"]);
}

#[test]
fn nothing_to_offer_when_everything_is_done() {
    let mut list = items(&["A||a", "B||b"]);
    for item in &mut list {
        item.status = ItemStatus::Done;
    }
    assert_eq!(parts(&list), []);
    assert_eq!(team_of(&plan(list), 4), None);
    assert_eq!(team_of(&plan(Vec::new()), 4), None);
}

#[test]
fn a_team_needs_two_parts_that_all_name_their_files() {
    let offered = |lines: &[&str], max| team_of(&plan(items(lines)), max).map(|p| ids(&p));
    assert_eq!(offered(&["A||a", "B|A|b"], 4), None, "one part");
    assert_eq!(offered(&["A||a", "B||"], 4), None, "B says no file");
    assert_eq!(offered(&["A||a", "B||b"], 1), None, "one agent at a time");
    let both = Some(vec!["A".to_owned(), "B".to_owned()]);
    assert_eq!(offered(&["A||a", "B||b"], 2), both);
    // An item without a file is fine beside one that has some.
    let joined = Some(vec!["A+C".to_owned(), "B".to_owned()]);
    assert_eq!(offered(&["A||a", "B||b", "C|A|"], 2), joined);
}

#[test]
fn the_smallest_parts_are_joined_down_to_the_limit() {
    let list = items(&["A||a", "B|A|b", "C||c", "D||d", "E|D|e"]);
    let team = team_of(&plan(list.clone()), 2).unwrap();
    assert_eq!(team.len(), 2);
    let all: usize = team.iter().map(|p| p.items.len()).sum();
    assert_eq!(all, 5, "no item is lost");
    assert_eq!(ids(&team), ["A+B", "C+D+E"]);
    assert_eq!(team[1].files, ["d", "e", "c"]);
    assert_eq!((&*team[1].id, &*team[1].title), ("C", "Do C"));
    assert_eq!(ids(&team_of(&plan(list), 9).unwrap()), ["A+B", "C", "D+E"]);
}

#[test]
fn a_long_title_is_cut() {
    let mut list = items(&["A||a"]);
    list[0].title = "é".repeat(200);
    let title = &parts(&list)[0].title;
    assert_eq!(title.chars().count(), 80);
    assert!(title.ends_with('…'));
}

#[test]
fn a_plan_too_large_is_never_cut() {
    let long = |start: &str| format!("{start}*{}", "a".repeat(100_000));
    let paths = |start: &str| format!("{start}/{}", "a/".repeat(50_000));
    for (a, b) in [(long(""), long("b")), (paths("**"), paths("**/b"))] {
        let list = items(&[&format!("A||{a}"), &format!("B||{b}")]);
        assert_eq!(super::parts(&list), None);
        assert_eq!(team_of(&plan(list), 4), None);
    }
    // Many small ones.
    let lines: Vec<String> = (0..7000).map(|n| format!("i{n}||f{n}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(team_of(&plan(items(&lines)), 4), None);
}

#[test]
fn a_large_plan_still_has_its_parts() {
    let lines: Vec<String> = (0..60)
        .map(|n| {
            let files = (0..20).map(|f| format!("src/crates/part-{n}/src/file_{f}.rs"));
            format!("i{n}||{}", files.collect::<Vec<_>>().join(" "))
        })
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    assert_eq!(parts(&items(&lines)).len(), 60);
}

#[test]
fn globs_and_folders_overlap() {
    let yes = [
        ("src/a.rs", "src/a.rs"),
        (r"src\A.rs", "./src/a.rs"),
        ("src/*.rs", "src/a.rs"),
        ("src/*.rs", "src/a.*"),
        ("src/**", "src/deep/er/a.rs"),
        ("src/**/a.rs", "src/a.rs"),
        ("**/*.rs", "src/x/a.rs"),
        ("**/b/*.rs", "a/**/c.rs"),
        ("src", "src/deep/a.rs"),
        ("src/", "src/*.rs"),
        ("src/?.rs", "src/a.rs"),
        ("src/x/../a.rs", "src/a.rs"),
        ("a*c", "abbc"),
        ("a*", "*c"),
        ("**", "anything"),
        (".", "anything/at/all"),
    ];
    for (a, b) in yes {
        assert!(overlap(a, b) && overlap(b, a), "{a} and {b}");
    }
    let no = [
        ("src/a.rs", "src/b.rs"),
        ("src/a.rs", "src/a.rs.bak"),
        ("src/*.rs", "src/deep/a.rs"),
        ("src/*.rs", "src/a.ts"),
        ("src/**/*.rs", "web/**/*.rs"),
        ("src/?.rs", "src/ab.rs"),
        ("src", "src2/a.rs"),
        ("", "a.rs"),
        ("  ", "**"),
    ];
    for (a, b) in no {
        assert!(!overlap(a, b) && !overlap(b, a), "{a} and {b}");
    }
}
