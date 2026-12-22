//! The log of the live demo execution.

use super::*;

pub(in crate::mock) fn clock(n: usize) -> String {
    let minutes = 14 * 60 + 2 + n / 3;
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

pub(in crate::mock) fn sample_log() -> Vec<LogEntry> {
    // One line: time, kind, text, step, agent, fact.
    let e = |time: &str, kind, text: &str, step: &str, agent: &str, fact: LogFact| LogEntry {
        time: time.into(),
        kind,
        text: text.into(),
        step: (!step.is_empty()).then(|| step.to_owned()),
        agent: (!agent.is_empty()).then(|| agent.to_owned()),
        fact,
    };
    let wrote = |path: &str| LogFact::Wrote(path.to_owned());
    let ran = |cmd: &str| LogFact::Ran(cmd.to_owned());
    use LogKind::*;
    let mut log = vec![
        e("13:40", Read, "docs/SPEC.md", "spec", "spec", LogFact::None),
        e(
            "13:41",
            Read,
            "src/tickets/mod.rs",
            "spec",
            "spec",
            LogFact::None,
        ),
        e(
            "13:43",
            Write,
            "write_artifact plan.md",
            "spec",
            "spec",
            LogFact::Artifact("plan.md".into()),
        ),
        e(
            "13:44",
            Event,
            "spec → terminée",
            "spec",
            "",
            LogFact::StepSucceeded,
        ),
        e(
            "13:45",
            Event,
            "validation-plan ? Valide le plan d'import",
            "validation-plan",
            "",
            LogFact::Review,
        ),
        e(
            "13:47",
            You,
            "Approuvé",
            "validation-plan",
            "",
            LogFact::Answered,
        ),
        e(
            "13:47",
            Event,
            "validation-plan → terminée",
            "validation-plan",
            "",
            LogFact::StepSucceeded,
        ),
        e(
            "13:48",
            Event,
            "point de reprise avant implementation",
            "implementation",
            "",
            LogFact::Checkpoint,
        ),
        e(
            "14:02",
            Read,
            "src/tickets/azure.rs",
            "implementation",
            "dev-1",
            LogFact::None,
        ),
        e(
            "14:03",
            Write,
            "src/tickets/azure.rs  +42 −3",
            "implementation",
            "dev-1",
            wrote("src/tickets/azure.rs"),
        ),
        e(
            "14:03",
            Command,
            "cargo test tickets::",
            "implementation",
            "dev-2",
            ran("cargo test tickets::"),
        ),
        e(
            "14:03",
            Command,
            "→ test result: ok. 11 passed; 0 failed",
            "implementation",
            "dev-2",
            LogFact::Tests {
                passed: 11,
                failed: 0,
            },
        ),
        e(
            "14:04",
            Mcp,
            "write_artifact ado_mapping.json",
            "implementation",
            "superviseur",
            LogFact::Artifact("ado_mapping.json".into()),
        ),
        e(
            "14:05",
            You,
            "« Garde le titre du ticket tel quel. »",
            "implementation",
            "",
            LogFact::Instruction,
        ),
        e(
            "14:05",
            Write,
            "src/tickets/mapping.rs  +18 −6",
            "implementation",
            "dev-1",
            wrote("src/tickets/mapping.rs"),
        ),
        e(
            "14:05",
            Event,
            "? Bash  psql $DATABASE_URL -f migrations/0042.sql",
            "implementation",
            "dev-2",
            LogFact::Permission,
        ),
        e(
            "14:06",
            Command,
            "→ error: could not compile `honeypot-store`",
            "implementation",
            "dev-3",
            LogFact::Error,
        ),
    ];
    // A long history, to exercise the virtualized list and "Copy all".
    log.extend((0..1500).map(synth_log_entry));
    log
}

pub(in crate::mock) fn synth_log_entry(n: usize) -> LogEntry {
    const FILES: &[&str] = &[
        "src/tickets/azure.rs",
        "src/tickets/mapping.rs",
        "src/engine/scheduler.rs",
        "src/store/jsonl.rs",
        "crates/honeypot-service/src/api.rs",
    ];
    const COMMANDS: &[&str] = &[
        "cargo test tickets::  →  11 réussis",
        "cargo clippy --all-targets  →  0 avertissement",
        "cargo fmt --check  →  ok",
        "git status --short  →  3 fichiers modifiés",
    ];
    const TOOLS: &[&str] = &[
        "write_artifact ado_mapping.json",
        "send_message superviseur",
        "list_artifacts",
    ];
    const AGENTS: &[&str] = &["dev-1", "dev-2", "dev-1", "superviseur", "dev-3"];
    let file = FILES[n % FILES.len()];
    let (kind, text, fact) = match n % 7 {
        0 | 1 | 4 => (LogKind::Read, file.to_owned(), LogFact::None),
        2 | 5 => (
            LogKind::Write,
            format!("{file}  +{} −{}", 3 + n % 17, n % 5),
            LogFact::Wrote(file.to_owned()),
        ),
        3 => {
            let command = COMMANDS[(n / 7) % COMMANDS.len()];
            (
                LogKind::Command,
                command.to_owned(),
                LogFact::Ran(command.to_owned()),
            )
        }
        _ => (
            LogKind::Mcp,
            TOOLS[(n / 7) % TOOLS.len()].to_owned(),
            LogFact::None,
        ),
    };
    let agent = if kind == LogKind::Mcp {
        "superviseur"
    } else {
        AGENTS[n % AGENTS.len()]
    };
    LogEntry {
        time: clock(n + 6),
        kind,
        text,
        step: Some("implementation".into()),
        agent: Some(agent.into()),
        fact,
    }
}
