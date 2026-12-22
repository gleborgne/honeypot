use super::*;
use crate::palette as theme;
use honeypot_i18n::tr;

#[test]
fn log_rows_carry_the_ranges_to_color() {
    let entry = LogEntry {
        time: "14:03".into(),
        kind: LogKind::Write,
        text: "src/a.rs  +4 −1".into(),
        ..Default::default()
    };
    let row = log_row(&entry);
    assert_eq!(&row.text[row.time.clone()], "14:03");
    assert_eq!(row.text[row.kind.clone()].trim(), tr("ui.log.kind.write"));
    assert!(row.text.ends_with("src/a.rs  +4 −1"));
}

#[test]
fn copy_all_contains_every_entry_not_only_the_rendered_rows() {
    let entries: Vec<LogEntry> = (0..5000)
        .map(|i| LogEntry {
            time: "10:00".into(),
            kind: LogKind::Read,
            text: format!("file-{i}.rs"),
            ..Default::default()
        })
        .collect();
    let text = log_to_text(&entries);
    assert_eq!(text.lines().count(), 5000);
    assert!(text.lines().next().unwrap().ends_with("file-0.rs"));
    assert!(text.lines().last().unwrap().ends_with("file-4999.rs"));
}

#[test]
fn log_filter_hides_reads_and_picks_kinds_and_text() {
    let line = |kind, agent: &str, text: &str, fact| LogEntry {
        kind,
        agent: Some(agent.into()),
        text: text.into(),
        fact,
        ..Default::default()
    };
    let entries = vec![
        line(LogKind::Read, "dev-1", "src/a.rs", LogFact::None),
        line(
            LogKind::Write,
            "dev-1",
            "src/a.rs  +1",
            LogFact::Wrote("src/a.rs".into()),
        ),
        line(
            LogKind::Command,
            "dev-2",
            "cargo test",
            LogFact::Ran("cargo test".into()),
        ),
        line(LogKind::Command, "dev-2", "error: boom", LogFact::Error),
        line(LogKind::Mcp, "supervisor", "list_artifacts", LogFact::None),
    ];
    let mut filter = LogFilter::default();
    // Reads hidden by default, everything else shown.
    assert_eq!(filter_log(&entries, &filter), [1, 2, 3, 4]);
    filter.show_reads = true;
    assert_eq!(filter_log(&entries, &filter), [0, 1, 2, 3, 4]);
    filter.show_reads = false;
    filter.errors = true;
    assert_eq!(filter_log(&entries, &filter), [3]);
    filter.writes = true;
    assert_eq!(filter_log(&entries, &filter), [1, 3]);
    let filter = LogFilter {
        search: "  DEV-2 ".into(),
        ..Default::default()
    };
    assert_eq!(filter_log(&entries, &filter), [2, 3]);
    let filter = LogFilter {
        search: "a.rs".into(),
        ..Default::default()
    };
    assert_eq!(filter_log(&entries, &filter), [1]);
}

#[test]
fn log_rows_carry_the_agent_column() {
    let entry = LogEntry {
        time: "14:03".into(),
        kind: LogKind::Command,
        text: "cargo test".into(),
        agent: Some("dev-2".into()),
        fact: LogFact::Error,
        ..Default::default()
    };
    let row = log_row(&entry);
    assert_eq!(&row.text[row.agent.clone()], "dev-2");
    assert_eq!(row.kind_color, theme::DANGER);
    assert!(row.text.ends_with(" cargo test"));
    let without = log_row(&LogEntry::default());
    assert!(without.agent.is_empty());
}
