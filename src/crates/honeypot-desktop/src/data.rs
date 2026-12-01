//! Fake data generators for the prototype (log lines, unified diff, kanban cards).
//! Deterministic xorshift PRNG: no external `rand` dependency.

use gpui_kit::SharedString;
use std::ops::Range;

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

// ---------------------------------------------------------------- live log

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Lecture,
    Ecriture,
    Commande,
    Mcp,
    Toi,
}

impl LogKind {
    pub fn label(self) -> &'static str {
        match self {
            LogKind::Lecture => "lecture",
            LogKind::Ecriture => "écriture",
            LogKind::Commande => "commande",
            LogKind::Mcp => "mcp",
            LogKind::Toi => "toi",
        }
    }
}

#[derive(Clone)]
pub struct LogLine {
    pub seq: usize,
    pub kind: LogKind,
    /// Full selectable row text: "HH:MM:SS  kind      message".
    pub text: SharedString,
    pub time_range: Range<usize>,
    pub kind_range: Range<usize>,
}

const FILES: &[&str] = &[
    "src/tickets/azure.rs",
    "src/tickets/mapping.rs",
    "src/engine/scheduler.rs",
    "src/engine/journal.rs",
    "src/store/jsonl.rs",
    "src/config/orchestration.rs",
    "crates/honeypot-core/src/lib.rs",
    "crates/honeypot-service/src/api.rs",
];

const COMMANDS: &[&str] = &[
    "cargo test tickets::  →  11 réussis",
    "cargo clippy --all-targets  →  0 avertissement",
    "cargo fmt --check  →  ok",
    "git status --short  →  3 fichiers modifiés",
    "cargo build -p honeypot-engine  →  Finished dev",
];

const MCP: &[&str] = &[
    "write_artifact ado_mapping.json",
    "ask_human « Quel format pour le titre ? »",
    "run_check tests-unitaires",
    "scratchpad.append « mapping validé »",
    "submit_verdict approuvé",
];

pub fn make_log_line(seq: usize, rng: &mut Rng) -> LogLine {
    let roll = rng.below(100);
    let kind = match roll {
        0..=34 => LogKind::Lecture,
        35..=69 => LogKind::Ecriture,
        70..=84 => LogKind::Commande,
        85..=97 => LogKind::Mcp,
        _ => LogKind::Toi,
    };
    let message = match kind {
        LogKind::Lecture => (*rng.pick(FILES)).to_string(),
        LogKind::Ecriture => format!("{}  +{} −{}", rng.pick(FILES), rng.below(90) + 1, rng.below(30)),
        LogKind::Commande => (*rng.pick(COMMANDS)).to_string(),
        LogKind::Mcp => (*rng.pick(MCP)).to_string(),
        LogKind::Toi => "« Garde le titre du ticket tel quel. »".to_string(),
    };
    let secs = 14 * 3600 + 2 * 60 + seq / 200;
    let time = format!("{:02}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60);
    // Pad by chars (not bytes): "écriture" has 8 chars but 9 bytes.
    let label = kind.label();
    let pad = " ".repeat(10usize.saturating_sub(label.chars().count()));
    let time_end = time.len();
    let kind_start = time_end + 2;
    let kind_end = kind_start + label.len();
    let text = format!("{time}  {label}{pad}{message}  #{seq}");
    LogLine {
        seq,
        kind,
        text: text.into(),
        time_range: 0..time_end,
        kind_range: kind_start..kind_end,
    }
}

// -------------------------------------------------------------------- diff

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    FileHeader,
    Hunk,
    Context,
    Added,
    Removed,
}

#[derive(Clone)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: SharedString,
}

/// Generates a fake unified diff of about `target` lines.
pub fn make_diff(target: usize) -> Vec<DiffLine> {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut out: Vec<DiffLine> = Vec::with_capacity(target + 16);
    let bodies = [
        "let mut events = Vec::with_capacity(self.pending.len());",
        "for step in run.steps.iter().filter(|s| s.is_ready()) {",
        "    tracing::debug!(step = %step.name, \"scheduling step\");",
        "    self.queue.push_back(step.clone());",
        "}",
        "fn resolve_orchestration(&self, id: &OrchestrationId) -> Result<Resolved> {",
        "    let raw = self.store.read_yaml(id)?;",
        "    Ok(Resolved::from_raw(raw, &self.agents)?)",
        "pub struct ExecutionJournal { path: PathBuf, writer: BufWriter<File> }",
        "match event { Event::Started { .. } => self.on_started(event), _ => {} }",
        "// Durable events are fsync'd; streaming deltas are not.",
        "self.writer.write_all(line.as_bytes())?;",
        "return Err(EngineError::StepFailed { name: step.name.clone() });",
        "const MAX_PARALLEL_AGENTS: usize = 4;",
    ];
    let mut file_no = 0;
    while out.len() < target {
        let file = FILES[file_no % FILES.len()];
        file_no += 1;
        out.push(DiffLine {
            kind: DiffKind::FileHeader,
            old_no: None,
            new_no: None,
            text: format!("diff --git a/{file} b/{file}").into(),
        });
        let hunks = 2 + rng.below(3);
        let mut old_no = 10u32;
        let mut new_no = 10u32;
        for _ in 0..hunks {
            let len = 12 + rng.below(14);
            out.push(DiffLine {
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                text: format!("@@ -{old_no},{len} +{new_no},{} @@ fn scheduler_tick()", len + 2).into(),
            });
            for _ in 0..len {
                let body = *rng.pick(&bodies);
                let roll = rng.below(10);
                let (kind, o, n, prefix) = match roll {
                    0..=1 => {
                        old_no += 1;
                        (DiffKind::Removed, Some(old_no), None, '-')
                    }
                    2..=4 => {
                        new_no += 1;
                        (DiffKind::Added, None, Some(new_no), '+')
                    }
                    _ => {
                        old_no += 1;
                        new_no += 1;
                        (DiffKind::Context, Some(old_no), Some(new_no), ' ')
                    }
                };
                out.push(DiffLine { kind, old_no: o, new_no: n, text: format!("{prefix}{body}").into() });
            }
            old_no += 20;
            new_no += 22;
        }
    }
    out.truncate(target);
    out
}

// ------------------------------------------------------------------ kanban

#[derive(Clone)]
pub struct Card {
    pub id: usize,
    pub project: &'static str,
    pub orchestration: &'static str,
    pub title: String,
    /// Number of completed steps out of 7.
    pub done: usize,
    pub tags: Vec<(String, TagKind)>,
}

#[derive(Clone, Copy)]
pub enum TagKind {
    Wait,
    Info,
    Ok,
    Run,
}

pub struct Column {
    pub name: &'static str,
    pub color: u32,
    pub cards: Vec<Card>,
}

pub fn make_kanban(total: usize) -> Vec<Column> {
    let mut cols = vec![
        Column { name: "À faire", color: 0x6A665E, cards: vec![] },
        Column { name: "En cours", color: 0x3E7BFA, cards: vec![] },
        Column { name: "Attend ta réponse", color: 0xE9A422, cards: vec![] },
        Column { name: "En relecture", color: 0x7A4B00, cards: vec![] },
        Column { name: "Terminé", color: 0x2F7D4F, cards: vec![] },
    ];
    let projects = ["honeypot", "inwink-front", "api-events"];
    let orchs = ["feature-standard", "bugfix"];
    let titles = [
        "Connecteur Codex en ACP",
        "Bouton Transformer en test",
        "Corriger le tri des sessions",
        "Import des tickets Azure DevOps",
        "Quota Claude dans la barre",
        "Migrer l'API dates",
        "Schéma JSON des orchestrations",
        "Export CSV des inscrits",
        "Thème sombre du back-office",
        "Journal JSONL versionné",
        "Webhook d'inscription",
    ];
    let mut rng = Rng(42);
    for id in 0..total {
        let col = match id % 10 {
            0..=2 => 0,
            3..=5 => 1,
            6 => 2,
            7 => 3,
            _ => 4,
        };
        let (done, tags) = match col {
            0 => (0, vec![("demain 9 h".to_string(), TagKind::Info)]),
            1 => (2 + rng.below(2), vec![("4 agents".to_string(), TagKind::Run), ("18 min".to_string(), TagKind::Info)]),
            2 => (1, vec![("plan à valider".to_string(), TagKind::Wait)]),
            3 => (4, vec![("14 fichiers".to_string(), TagKind::Info)]),
            _ => (7, vec![(format!("PR #{}", 40 + id), TagKind::Ok)]),
        };
        cols[col].cards.push(Card {
            id,
            project: projects[rng.below(projects.len())],
            orchestration: orchs[rng.below(orchs.len())],
            title: format!("{} ({id})", titles[rng.below(titles.len())]),
            done,
            tags,
        });
    }
    cols
}
