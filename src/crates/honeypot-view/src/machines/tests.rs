use honeypot_client::HarnessUsage;
use jiff::ToSpan;

use super::*;

#[test]
fn only_the_mouth_of_a_tunnel_is_an_address() {
    let there = Ok("http://127.0.0.1:7421".to_owned());
    for text in [
        "7421",
        "127.0.0.1:7421",
        " localhost:7421 ",
        "http://127.0.0.1:7421/",
        "HTTP://LOCALHOST:7421",
    ] {
        assert_eq!(tunnel_address(text), there, "{text}");
    }
    assert_eq!(tunnel_address("  "), Err(BadAddress::Empty));
    assert_eq!(tunnel_address("localhost"), Err(BadAddress::NoPort));
    for text in [
        "atelier.local:7421",
        "192.168.1.20:7421",
        "https://127.0.0.1:7421",
        "http://127.0.0.1.evil.com:80",
    ] {
        assert_eq!(tunnel_address(text), Err(BadAddress::NotLocal), "{text}");
    }
    for text in [
        "99999",
        "0",
        "localhost:x",
        "http://me@127.0.0.1:7421",
        "127.0.0.1:7421/api",
    ] {
        assert_eq!(tunnel_address(text), Err(BadAddress::Unreadable), "{text}");
    }
}

fn silent(heard: Option<Timestamp>) -> LinkView {
    LinkView {
        state: LinkState::Broken(Trouble::Silent),
        heard,
        ..LinkView::default()
    }
}

#[test]
fn a_silent_machine_says_since_when() {
    honeypot_i18n::set_locale("en");
    let now = Timestamp::now();
    let heard = now.checked_sub(12.minutes()).unwrap();
    let view = silent(Some(heard));
    let line = trouble_line("macbook", &view, now).unwrap();
    assert!(
        line.contains("macbook") && line.contains("12 min"),
        "{line}"
    );
    assert!(shown_as_of(&view, 1).is_some() && shown_as_of(&view, 0).is_none());
    // Never heard since the app started: no time to give.
    let view = silent(None);
    assert!(trouble_line("macbook", &view, now).is_some());
    assert_eq!((shown_as_of(&view, 3), last_news(&view)), (None, None));
    let ready = LinkView {
        state: LinkState::Ready,
        ..LinkView::default()
    };
    assert_eq!(trouble_line("macbook", &ready, now), None);
    assert_eq!(why_not(&ready, now), None);
}

#[test]
fn what_the_person_must_fix_does_not_look_silent() {
    let broken = |trouble| LinkView {
        state: LinkState::Broken(trouble),
        ..LinkView::default()
    };
    assert_eq!(look(&broken(Trouble::Silent)), Look::Silent);
    assert_eq!(look(&broken(Trouble::KeyRefused)), Look::ToFix);
    assert_eq!(
        look(&broken(Trouble::ServiceTooOld("1".into()))),
        Look::ToFix
    );
}

#[test]
fn the_free_places_of_all_the_tools_are_counted() {
    honeypot_i18n::set_locale("en");
    let harness = |used, total| HarnessUsage {
        name: "x".into(),
        used,
        total,
    };
    let counters = Counters {
        harnesses: vec![harness(3, 4), harness(0, 4)],
        ..Counters::default()
    };
    let there = places(&counters);
    assert_eq!((there.used, there.total), (3, 8));
    assert!(there.free().unwrap().contains('5'));
    // More at work than allowed (the limit was lowered): none free, not less.
    let full = Places { used: 5, total: 4 };
    assert!(full.free().unwrap().contains('0'));
    assert_eq!(Places::default().free(), None);
}

#[test]
fn a_machine_is_added_once_and_never_this_one() {
    let profile = Profile {
        id: "m1".into(),
        name: "tower".into(),
        url: "http://127.0.0.1:7421".into(),
        os: "linux".into(),
    };
    let here = MachineId::from("m0");
    let known = |id: &str| already_known(&id.into(), Some(&here), std::slice::from_ref(&profile));
    assert!(known("m0").is_some());
    assert!(known("m1").unwrap().contains("tower"));
    assert_eq!(known("m2"), None);
}

#[test]
fn a_project_goes_along_when_the_other_machine_has_it() {
    let ids = |names: &[&str]| {
        names
            .iter()
            .map(|n| ProjectId::from(*n))
            .collect::<Vec<_>>()
    };
    let kept = same_project(&ids(&["web", "api"]), &ids(&["api", "docs"]));
    assert_eq!(kept, ids(&["api"]));

    honeypot_i18n::set_locale("en");
    let line = |chosen: &[&str]| where_line("linux", &ids(chosen), &ids(&["api", "docs"]));
    let (none, there, missing) = (line(&[]), line(&["api"]), line(&["api", "web"]));
    assert!(none != there && there != missing && missing != none);
    assert!(there.starts_with("Linux"), "{there}");
}

#[test]
fn the_dialog_says_which_commit_the_agent_starts_from() {
    honeypot_i18n::set_locale("en");
    let repo = |name: &str, branch: Option<&str>, commit: Option<&str>| LaunchRepo {
        name: name.into(),
        branch: branch.map(Into::into),
        commit: commit.map(Into::into),
    };
    let one = start_lines("tower", &[repo("web", Some("main"), Some("4ebdb0c"))]);
    assert_eq!(one.len(), 1);
    assert!(one[0].contains("main") && one[0].contains("4ebdb0c") && !one[0].contains("web"));
    let two = [
        repo("web", Some("main"), Some("4ebdb0c")),
        repo("api", None, Some("39118be")),
    ];
    let lines = start_lines("tower", &two);
    assert!(lines[0].contains("web") && lines[1].contains("api") && lines[1].contains("39118be"));
    // An older service does not say: better one honest line than half of the answer.
    let older = [repo("web", Some("main"), None), two[1].clone()];
    let lines = start_lines("tower", &older);
    assert!(lines.len() == 1 && lines[0].contains("tower"), "{lines:?}");
    assert_eq!(start_lines("tower", &[]).len(), 1);
}

#[test]
fn the_free_places_are_said_when_they_are_known() {
    honeypot_i18n::set_locale("en");
    let known = ready_line("dev", Places { used: 3, total: 8 });
    assert!(known.contains("dev") && known.contains('5'), "{known}");
    let unknown = ready_line("dev", Places::default());
    assert!(
        unknown.contains("dev") && !unknown.contains('0'),
        "{unknown}"
    );
}

#[test]
fn help_is_given_only_where_the_person_can_act() {
    let help = |trouble| {
        trouble_help(&LinkView {
            state: LinkState::Broken(trouble),
            ..LinkView::default()
        })
    };
    assert!(help(Trouble::Silent).is_some() && help(Trouble::KeyRefused).is_some());
    assert_eq!(help(Trouble::ServiceTooOld("1".into())), None);
    assert_eq!(trouble_help(&LinkView::default()), None);
}
