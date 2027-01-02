//! `honeypot traces`: what the performance traces say, without the service.

use honeypot_core::TokenUsage;
use honeypot_i18n::{t, translate};
use honeypot_store::DataLayout;
use honeypot_trace::summary::{Spread, Summary, TurnSum, Upkeep};
use honeypot_trace::{Cause, Line, NoteEnd, What, read};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::args::TracesArgs;

/// Most rows of the lists that can be long.
const ROWS: usize = 15;

pub(super) fn traces(layout: &DataLayout, args: &TracesArgs) -> anyhow::Result<()> {
    let since = Timestamp::now().checked_sub(SignedDuration::from_hours(24 * i64::from(args.days)));
    let reading = read(&layout.traces_dir(), since.ok())?;
    let mut lines = reading.lines;
    // Before the task is chosen: nobody knows whose they were.
    let lost = lines.iter().filter_map(|line| match line.what {
        What::Lost { count } => Some(count),
        _ => None,
    });
    let gaps = gaps(lost.sum(), reading.unread);
    if let Some(task) = &args.task {
        lines.retain(|line| line.task.as_ref().is_some_and(|id| id.contains(task)));
    }
    if args.json {
        for line in &lines {
            println!("{}", serde_json::to_string(line)?);
        }
        // Apart from the lines, which a program reads.
        for gap in gaps {
            eprintln!("{gap}");
        }
        return Ok(());
    }
    let dir = layout.traces_dir();
    println!(
        "{}",
        t!(
            "cli.traces.files",
            dir = dir.display(),
            count = reading.files,
            size = bytes(reading.bytes)
        )
    );
    if lines.is_empty() {
        println!("{}", t!("cli.traces.empty"));
    } else if args.timeline {
        timeline(&lines);
    } else {
        summary(&Summary::of(&lines));
    }
    for gap in gaps {
        println!("\n{gap}");
    }
    Ok(())
}

/// What is missing, whatever was asked for.
fn gaps(lost: u64, unread: usize) -> Vec<String> {
    let mut gaps = Vec::new();
    if lost > 0 {
        gaps.push(t!("cli.traces.lost", count = lost));
    }
    if unread > 0 {
        gaps.push(t!("cli.traces.unread", count = unread));
    }
    gaps
}

fn summary(sum: &Summary) {
    agents(sum);
    models(sum);
    causes(sum);
    tools(sum);
    concierge(sum);
    upkeep(sum);
    calls(sum);
}

fn agents(sum: &Summary) {
    if sum.agents.is_empty() {
        return;
    }
    title("cli.traces.agents");
    let mut rows = vec![heads(&[
        "agent", "turns", "work", "tools", "queue", "start", "first", "read", "cached", "written",
        "given",
    ])];
    let mut agents: Vec<_> = sum.agents.iter().collect();
    agents.sort_by_key(|a| std::cmp::Reverse(a.turns.ms));
    for a in agents.iter().take(ROWS) {
        let run = a.run.get(a.run.len().saturating_sub(4)..).unwrap_or("");
        let models: Vec<&str> = a.models.iter().map(String::as_str).collect();
        let model = if models.is_empty() {
            "-".to_owned()
        } else {
            models.join("+")
        };
        let mut row = vec![
            format!("{} …{run} {model}", a.agent),
            a.turns.turns.to_string(),
            time(a.turns.ms),
            time(a.turns.tools_ms),
            time(a.queued_ms),
            time(a.start_ms),
            a.first_ms.map_or_else(unknown, time),
        ];
        row.extend(tokens(
            a.turns.tokens,
            a.turns.uncounted,
            a.turns.cache_unknown,
            a.turns.turns,
        ));
        row.push(bytes(a.given_bytes + a.turns.own_bytes));
        rows.push(row);
    }
    table(&rows);
    more(agents.len());
    if sum.asked > 0 {
        let waited = time(sum.asked_ms);
        println!(
            "{}",
            t!("cli.traces.asked", count = sum.asked, time = waited)
        );
    }
}

fn causes(sum: &Summary) {
    if sum.causes.is_empty() {
        return;
    }
    title("cli.traces.causes");
    let mut rows = vec![heads(&[
        "cause", "turns", "work", "read", "cached", "written", "given",
    ])];
    for (causes, turn) in &sum.causes {
        rows.push(turns_row(cause_names(causes.iter()), turn));
    }
    rows.push(turns_row(t!("cli.traces.total"), &sum.turns()));
    table(&rows);
    println!("{}", t!("cli.traces.given_note"));
}

fn models(sum: &Summary) {
    if sum.models.is_empty() {
        return;
    }
    title("cli.traces.models");
    let mut rows = vec![heads(&[
        "model", "turns", "work", "read", "cached", "written", "given",
    ])];
    let of = |(name, turn): (&String, &TurnSum)| turns_row(name.clone(), turn);
    rows.extend(sum.models.iter().map(of));
    table(&rows);
}

fn turns_row(name: String, turn: &TurnSum) -> Vec<String> {
    let mut row = vec![name, turn.turns.to_string(), time(turn.ms)];
    row.extend(tokens(
        turn.tokens,
        turn.uncounted,
        turn.cache_unknown,
        turn.turns,
    ));
    row.push(bytes(turn.own_bytes));
    row
}

fn tools(sum: &Summary) {
    if sum.tools.is_empty() {
        return;
    }
    title("cli.traces.tools");
    let mut rows = vec![heads(&["tool", "count", "time", "failed", "sent", "got"])];
    for (name, used) in sum.tools.iter().take(ROWS) {
        rows.push(vec![
            name.clone(),
            used.n.to_string(),
            time(used.ms),
            used.failed.to_string(),
            bytes(used.sent),
            bytes(used.read),
        ]);
    }
    table(&rows);
    more(sum.tools.len());
}

fn concierge(sum: &Summary) {
    if sum.concierge.is_empty() {
        return;
    }
    title("cli.traces.concierge");
    let mut rows = vec![heads(&[
        "work", "count", "failed", "time", "queue", "read", "cached", "written", "given",
    ])];
    for (work, c) in &sum.concierge {
        let mut row = vec![
            work.clone(),
            c.sessions.to_string(),
            c.failed.to_string(),
            time(c.ms),
            time(c.queued_ms),
        ];
        row.extend(tokens(c.tokens, c.uncounted, c.cache_unknown, c.sessions));
        row.push(bytes(c.given_bytes));
        rows.push(row);
    }
    table(&rows);
}

fn upkeep(sum: &Summary) {
    let u = &sum.upkeep;
    title("cli.traces.upkeep");
    if *u == Upkeep::default() {
        println!("{}", t!("cli.traces.upkeep_none"));
        return;
    }
    let late = |spread: Spread| {
        let of = |ms: Option<u64>| ms.map_or_else(unknown, time);
        (of(spread.half), of(spread.most))
    };
    let (half, most) = late(u.batch_late);
    println!(
        "{}",
        t!(
            "cli.traces.batches",
            count = u.batches,
            half = half,
            most = most
        )
    );
    let (half, most) = late(u.note_late);
    println!(
        "{}",
        t!(
            "cli.traces.notes",
            count = u.notes,
            half = half,
            most = most
        )
    );
    for (why, count) in &u.no_note {
        println!("{}", t!("cli.traces.no_note", why = why, count = count));
    }
    if u.corrected > 0 {
        println!("{}", t!("cli.traces.corrected", count = u.corrected));
    }
    if u.refused_lines > 0 {
        println!("{}", t!("cli.traces.refused", count = u.refused_lines));
    }
    println!(
        "{}",
        t!(
            "cli.traces.documents",
            count = u.documents,
            again = u.new_versions,
            editions = u.editions
        )
    );
}

fn calls(sum: &Summary) {
    if !sum.calls.is_empty() {
        title("cli.traces.calls");
        let mut rows = vec![heads(&["call", "count", "time", "mean", "max", "got"])];
        for c in sum.calls.iter().take(ROWS) {
            rows.push(vec![
                format!("{} {}", word(&c.family), c.name),
                c.count.to_string(),
                time(c.total_ms),
                time(c.total_ms / c.count.max(1)),
                time(c.max_ms),
                bytes(c.bytes),
            ]);
        }
        table(&rows);
        more(sum.calls.len());
    }
    if !sum.slowest.is_empty() {
        title("cli.traces.slowest");
        timeline(&sum.slowest);
    }
}

/// One row per line: when, how long, who, what.
fn timeline(lines: &[Line]) {
    let zone = TimeZone::system();
    let mut rows = Vec::new();
    for line in lines {
        let (kind, detail) = match &line.what {
            What::Calls { .. } | What::Lost { .. } | What::Unknown => continue,
            What::Service { version, .. } => ("service", version.clone()),
            What::Run { status } => ("run", word(status)),
            What::Step { step, state } => ("step", format!("{step} {}", word(state))),
            What::Created {
                profile, parent, ..
            } => (
                "created",
                format!("{profile} ← {}", parent.as_deref().unwrap_or("-")),
            ),
            What::Status { status } => ("status", word(status)),
            What::Asked { kind, .. } => ("asked", kind.clone()),
            What::Answered {
                withdrawn: true, ..
            } => ("withdrawn", String::new()),
            What::Answered { concierge, .. } => (
                "answered",
                if *concierge {
                    t!("cli.traces.cause.concierge")
                } else {
                    String::new()
                },
            ),
            What::Prepared { failed } => ("prepared", failure(*failed)),
            What::Corrected { .. } => ("corrected", String::new()),
            What::Session(s) => (
                "session",
                format!(
                    "{} {} {}",
                    s.harness,
                    s.model.as_deref().unwrap_or("-"),
                    failure(s.failed)
                ),
            ),
            What::Turn(work) => {
                let end = work.end.as_ref().map_or_else(unknown, word);
                let causes = cause_names(work.causes.iter());
                let [read, cached, written] = tokens(
                    work.tokens.unwrap_or_default(),
                    u32::from(work.tokens.is_none()),
                    0,
                    1,
                );
                (
                    "turn",
                    format!("{causes} → {end} · {read} / {cached} / {written}"),
                )
            }
            What::Tool { tool, program, .. } => (
                "tool",
                format!("{tool} {}", program.as_deref().unwrap_or("")),
            ),
            What::Concierge { work, outcome, .. } => ("concierge", format!("{work} {outcome}")),
            What::Batch { number, .. } => ("batch", number.to_string()),
            What::Note { end, .. } => (
                "note",
                match end {
                    NoteEnd::Saved => "✓".to_owned(),
                    NoteEnd::None(why) => why.clone(),
                },
            ),
            What::Document { name, version, .. } => ("document", format!("{name} v{version}")),
            What::Edition { revision, .. } => ("edition", revision.to_string()),
            What::Slow { family, name } => ("slow", format!("{} {name}", word(family))),
        };
        let at = line.at.to_zoned_datetime(zone.clone());
        rows.push(vec![
            at.strftime("%m-%d %H:%M:%S%.3f").to_string(),
            line.ms.map(time).unwrap_or_default(),
            line.agent.clone().unwrap_or_default(),
            translate(&format!("cli.traces.kind.{kind}"), &[]),
            detail,
        ]);
    }
    table(&rows);
}

fn title(key: &str) {
    println!("\n{}", translate(key, &[]));
}

fn heads(names: &[&str]) -> Vec<String> {
    let of = |name: &&str| translate(&format!("cli.traces.col.{name}"), &[]);
    names.iter().map(of).collect()
}

fn cause_names<'a>(causes: impl Iterator<Item = &'a Cause>) -> String {
    let names: Vec<String> = causes
        .map(|cause| translate(&format!("cli.traces.cause.{}", word(cause)), &[]))
        .collect();
    if names.is_empty() {
        return unknown();
    }
    names.join(" + ")
}

/// The name a value has in the traces.
fn word(value: &impl serde::Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or("?").to_owned()
}

fn more(all: usize) {
    if all > ROWS {
        println!("{}", t!("cli.traces.more", count = all - ROWS));
    }
}

fn failure(failed: bool) -> String {
    if failed {
        t!("cli.traces.failure")
    } else {
        String::new()
    }
}

fn unknown() -> String {
    "?".to_owned()
}

/// Read, read from a cache, written. `+?`: a part was not counted.
fn tokens(tokens: TokenUsage, uncounted: u32, cache_unknown: u32, all: u32) -> [String; 3] {
    if uncounted >= all {
        return [unknown(), unknown(), unknown()];
    }
    let of = |n: u64, missing: u32| {
        let mark = if missing > 0 { "+?" } else { "" };
        format!("{}{mark}", short(n))
    };
    let cached = tokens.cached_input_tokens;
    [
        of(tokens.input_tokens, uncounted),
        cached.map_or_else(unknown, |n| of(n, uncounted + cache_unknown)),
        of(tokens.output_tokens, uncounted),
    ]
}

#[expect(clippy::cast_precision_loss, reason = "for the eyes")]
fn short(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

#[expect(clippy::cast_precision_loss, reason = "for the eyes")]
fn bytes(n: u64) -> String {
    match n {
        0..1_024 => format!("{n} B"),
        1_024..1_048_576 => format!("{:.1} KB", n as f64 / 1_024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

fn time(ms: u64) -> String {
    match ms {
        0..1_000 => format!("{ms} ms"),
        1_000..60_000 => format!("{}.{} s", ms / 1_000, ms % 1_000 / 100),
        60_000..3_600_000 => format!("{} min {:02}", ms / 60_000, ms % 60_000 / 1_000),
        _ => format!("{} h {:02}", ms / 3_600_000, ms % 3_600_000 / 60_000),
    }
}

/// Columns of the same width; the first line gives their names.
fn table(rows: &[Vec<String>]) {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let width = |column| {
        let cells = rows.iter().filter_map(|row| row.get(column));
        cells
            .map(|cell: &String| cell.chars().count())
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..columns).map(width).collect();
    for row in rows {
        let cells = row.iter().zip(&widths);
        let text: Vec<String> = cells.map(|(cell, w)| format!("{cell:<w$}")).collect();
        println!("  {}", text.join("  ").trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_short() {
        assert_eq!(
            [time(950), time(61_500), time(3_700_000)],
            ["950 ms", "1 min 01", "1 h 01"]
        );
        assert_eq!([short(999), short(1_250_000)], ["999", "1.2M"]);
        assert_eq!(bytes(2_048), "2.0 KB");
    }

    #[test]
    fn a_part_that_was_not_counted_is_never_told_as_zero() {
        let none = TokenUsage::default();
        assert_eq!(tokens(none, 2, 0, 2), ["?", "?", "?"]);
        let some = TokenUsage {
            input_tokens: 5,
            output_tokens: 1,
            cached_input_tokens: None,
        };
        assert_eq!(tokens(some, 1, 0, 2), ["5+?", "?", "1+?"]);
        let half = TokenUsage {
            cached_input_tokens: Some(4),
            ..some
        };
        assert_eq!(tokens(half, 0, 1, 2), ["5", "4+?", "1"]);
        assert_eq!(tokens(half, 0, 0, 2), ["5", "4", "1"]);
    }

    /// The keys made from names: no other test looks for them.
    #[test]
    fn every_name_has_its_words() {
        let known = |key: String| assert_ne!(translate(&key, &[]), key);
        for cause in [
            Cause::Start,
            Cause::Human,
            Cause::Concierge,
            Cause::Answer,
            Cause::Agents,
            Cause::Reminder,
            Cause::Restart,
            Cause::Account,
        ] {
            known(format!("cli.traces.cause.{}", word(&cause)));
        }
        for kind in [
            "service",
            "run",
            "step",
            "created",
            "status",
            "asked",
            "answered",
            "withdrawn",
            "prepared",
            "corrected",
            "session",
            "turn",
            "tool",
            "concierge",
            "batch",
            "note",
            "document",
            "edition",
            "slow",
        ] {
            known(format!("cli.traces.kind.{kind}"));
        }
        for column in [
            "agent", "turns", "work", "tools", "queue", "start", "first", "read", "cached",
            "written", "given", "cause", "tool", "count", "time", "failed", "sent", "got", "call",
            "mean", "max", "model",
        ] {
            known(format!("cli.traces.col.{column}"));
        }
    }
}
