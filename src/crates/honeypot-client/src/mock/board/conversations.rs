//! The conversations of the agents of [`BIG_TASK`]: orders, answers, tool calls with their
//! results, a failure, pictures, and a call which still runs.

use base64::Engine as _;
use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{
    Actor, AgentRef, Attachment, BackgroundCommand, BackgroundKind, BackgroundStatus,
    MessageDelivery,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::{BIG_TASK, exec_id, mock_ago};
use crate::mock::sample_png;

/// Writes a conversation while its clock runs.
struct Script {
    entries: Vec<TranscriptEntry>,
    now: Timestamp,
}

impl Script {
    fn started(minutes_ago: i64) -> Self {
        Self {
            entries: Vec::new(),
            now: mock_ago(minutes_ago * 60),
        }
    }

    fn wait(&mut self, seconds: i64) {
        self.now += SignedDuration::from_secs(seconds);
    }

    fn push(&mut self, item: TranscriptItem) {
        self.entries.push(TranscriptEntry {
            seq: self.entries.len() as u64 + 1,
            ts: self.now,
            item,
        });
    }

    fn asked(&mut self, from: Actor, text: &str, images: &[&str]) {
        let id = format!("m{}", self.entries.len() + 1);
        let attachments = images
            .iter()
            .map(|file| Attachment {
                id: format!("{id}-{file}"),
                media_type: "image/png".into(),
                size: 48_000,
                file: (*file).into(),
            })
            .collect();
        self.push(TranscriptItem::HumanMessage {
            id,
            text: text.into(),
            attachments,
            delivery: MessageDelivery::Immediate,
            delivered: true,
            from,
        });
        self.wait(6);
    }

    fn said(&mut self, text: &str) {
        self.push(TranscriptItem::AgentMessage { text: text.into() });
        self.wait(4);
    }

    fn call(&mut self, tool: &str, input: Value, seconds: i64, output: Value, is_error: bool) {
        self.push(TranscriptItem::ToolCall {
            call_id: None,
            tool: tool.into(),
            input,
            output: Some(output),
            is_error,
            ended_at: Some(self.now + SignedDuration::from_secs(seconds)),
            attachments: Vec::new(),
        });
        self.wait(seconds + 2);
    }

    /// A picture the agent makes with a tool of its harness.
    fn drew(&mut self, name: &str, prompt: &str) {
        let file = format!("{name}.png");
        self.push(TranscriptItem::ToolCall {
            call_id: None,
            tool: "generate_image".into(),
            input: json!({ "ImageName": name, "Prompt": prompt }),
            output: Some(json!([])),
            is_error: false,
            ended_at: Some(self.now + SignedDuration::from_secs(18)),
            attachments: vec![Attachment {
                id: name.into(),
                media_type: "image/png".into(),
                size: 48_000,
                file,
            }],
        });
        self.wait(20);
    }

    fn read(&mut self, file: &str, text: &str) {
        self.call("Read", json!({ "file_path": file }), 0, text.into(), false);
    }

    fn edit(&mut self, file: &str, before: &str, after: &str) {
        let input = json!({ "file_path": file, "old_string": before, "new_string": after });
        self.call("Edit", input, 0, "The file was updated.".into(), false);
    }

    fn run(&mut self, command: &str, why: &str, seconds: i64, output: &str, failed: bool) {
        let input = json!({ "command": command, "description": why });
        self.call("Bash", input, seconds, output.into(), failed);
    }

    /// `seconds`: how long it ran.
    fn background(&mut self, what: &str, status: BackgroundStatus, seconds: Option<i64>) {
        self.push(TranscriptItem::BackgroundCommand {
            command: BackgroundCommand {
                id: format!("b{}", self.entries.len() + 1),
                kind: BackgroundKind::Command,
                description: what.into(),
                status,
            },
            ended_at: seconds.map(|seconds| self.now + SignedDuration::from_secs(seconds)),
        });
        self.wait(2);
    }

    fn over(&mut self) {
        self.push(TranscriptItem::TurnCompleted);
    }
}

/// By agent id.
pub(in crate::mock) fn sample_agent_chats() -> Vec<(String, Vec<TranscriptEntry>)> {
    vec![
        ("lot-6".into(), lot_6()),
        ("chantier".into(), lead()),
        ("lot-5".into(), lot_5()),
    ]
}

fn from_lead() -> Actor {
    Actor::Agent(AgentRef {
        execution: exec_id(BIG_TASK),
        agent: "chantier".into(),
    })
}

fn lead() -> Vec<TranscriptEntry> {
    let mut talk = Script::started(4);
    talk.said(
        "Les lots 1 à 4 sont fusionnés. Les lots 5 et 6 avancent en même temps : ils ne touchent \
         pas les mêmes fichiers.",
    );
    talk.entries
}

fn lot_5() -> Vec<TranscriptEntry> {
    let mut talk = Script::started(3);
    talk.asked(
        from_lead(),
        "Réponds aux remarques de la relecture, puis range le code.",
        &[],
    );
    talk.edit(
        "src/app/boot.ts",
        "  await Menu.load();\n  createRoot(root).render(Router());",
        "  createRoot(root).render(Router());\n  later(() => Menu.load());",
    );
    talk.background("Vérifie les types", BackgroundStatus::Failed, Some(9));
    talk.background("Construit l'application", BackgroundStatus::Running, None);
    talk.said("Le menu se charge maintenant après la page. Je vérifie que rien d'autre n'a bougé.");
    talk.now = mock_ago(42);
    talk.push(TranscriptItem::ToolCall {
        call_id: None,
        tool: "Bash".into(),
        input: json!({ "command": "npm test", "description": "Lance les tests" }),
        output: None,
        is_error: false,
        ended_at: None,
        attachments: Vec::new(),
    });
    talk.entries
}

fn lot_6() -> Vec<TranscriptEntry> {
    let mut talk = Script::started(58);
    talk.asked(
        from_lead(),
        "Lot 6 : la liste des sessions est demandée plusieurs fois au service. Fais en sorte \
         qu'elle soit lue **une seule fois** par événement.\n\n\
         - Ne touche pas à `src/app/`, le lot 5 y travaille.\n\
         - Mesure avant et après.",
        &[],
    );
    talk.said("Je cherche d'abord où les sessions sont chargées.");
    talk.call(
        "Grep",
        json!({ "pattern": "loadSessions", "path": "src" }),
        0,
        "src/pages/programme.tsx:2\nsrc/pages/programme.tsx:11\nsrc/sessions/loader.ts:10".into(),
        false,
    );
    for file in [
        "src/pages/programme.tsx",
        "src/sessions/loader.ts",
        "src/sessions/types.ts",
    ] {
        talk.read(file, LOADER);
    }
    talk.run(
        "npm run mesure",
        "Mesure le chargement",
        96,
        "programme  1 812 ms  3 appels\nintervenants  640 ms  1 appel",
        false,
    );
    talk.said(
        "La page programme demande la liste **trois fois**. Je propose de garder la première \
         réponse et de la donner aux deux autres.\n\n\
         | Page | Appels | Temps |\n\
         |------|--------|-------|\n\
         | Programme | 3 | 1,8 s |\n\
         | Intervenants | 1 | 0,6 s |",
    );
    talk.over();

    talk.wait(11 * 60);
    talk.asked(
        Actor::Human,
        "Oui, fais ça. Vérifie aussi que la page s'affiche toujours comme sur cette image.",
        &["programme.png"],
    );
    talk.push(TranscriptItem::Compacted {
        tokens_before: Some(171_000),
        tokens_after: Some(24_000),
    });
    talk.call(
        "Write",
        json!({ "file_path": "src/sessions/cache.ts", "content": CACHE }),
        0,
        "The file was created.".into(),
        false,
    );
    talk.edit(
        "src/sessions/loader.ts",
        "/** Les sessions d'un événement. */\n\
         export function loadSessions(eventId: string): Promise<Session[]> {\n\
         \x20 return fetchSessions(eventId);\n}",
        "/** Les sessions d'un événement, lues une seule fois. */\n\
         export function loadSessions(eventId: string): Promise<Session[]> {\n\
         \x20 return remember(eventId, () => fetchSessions(eventId));\n}",
    );
    talk.run(
        "npm test -- sessions",
        "Lance les tests des sessions",
        9,
        "FAIL tests/sessions.test.ts\n\
         ReferenceError: remember is not defined\n\
         \x20 at loadSessions (src/sessions/loader.ts:11:3)\n\n\
         1 failed, 11 passed",
        true,
    );
    talk.said("J'ai oublié d'importer la fonction. Je corrige.");
    talk.edit(
        "src/sessions/loader.ts",
        "import type { Session } from \"./types\";",
        "import { remember } from \"./cache\";\nimport type { Session } from \"./types\";",
    );
    talk.run(
        "npm test -- sessions",
        "Lance les tests des sessions",
        11,
        "PASS tests/sessions.test.ts\n\n12 passed",
        false,
    );
    let shot = base64::engine::general_purpose::STANDARD.encode(sample_png());
    let picture = |shot: &str| {
        json!({ "type": "image",
            "source": { "type": "base64", "media_type": "image/png", "data": shot } })
    };
    talk.call(
        "mcp__browser__take_screenshot",
        json!({ "url": "http://localhost:5173/salon" }),
        3,
        json!([picture(&shot), picture(&shot)]),
        false,
    );
    talk.said(
        "C'est fait : la liste est demandée une fois, puis lue en mémoire. La page est la même \
         que sur ton image.\n\n\
         - La page programme passe de 1,8 s à 0,4 s.\n\
         - Les 12 tests des sessions passent.\n\n\
         Les mesures sont dans `audit-performance`.",
    );
    talk.over();

    talk.wait(6 * 60);
    talk.asked(
        Actor::Human,
        "Et si une session change pendant l'événement ?",
        &[],
    );
    talk.edit(
        "src/sessions/cache.ts",
        "const lists = new Map<string, Promise<Session[]>>();",
        "/** Durée de vie d'une liste en mémoire. */\n\
         const LIFETIME_MS = 5 * 60 * 1000;\n\n\
         const lists = new Map<string, { at: number; sessions: Promise<Session[]> }>();",
    );
    talk.call(
        "Write",
        json!({ "file_path": "tests/sessions.test.ts", "content": CACHE_TEST }),
        0,
        "The file was created.".into(),
        false,
    );
    talk.run(
        "npm test -- sessions",
        "Lance les tests des sessions",
        12,
        "PASS tests/sessions.test.ts\n\n13 passed",
        false,
    );
    talk.drew("cache-lifetime", "Un schéma de la durée de vie de la liste");
    talk.said(
        "Aujourd'hui, la page garderait l'ancienne liste. J'ai donc ajouté une durée de vie : \
         après ce délai, la liste est demandée à nouveau. Je dois choisir ce délai : je te pose \
         la question.",
    );
    talk.entries
}

const LOADER: &str = r#"import { api } from "../app/api";
import type { Session } from "./types";

async function fetchSessions(eventId: string): Promise<Session[]> {
  const answer = await api.get(`/events/${eventId}/sessions`);
  return answer.items;
}

/** Les sessions d'un événement. */
export function loadSessions(eventId: string): Promise<Session[]> {
  return fetchSessions(eventId);
}
"#;

const CACHE: &str = r#"import type { Session } from "./types";

const lists = new Map<string, Promise<Session[]>>();

/** La liste déjà demandée, ou celle que `load` va chercher. */
export function remember(
  eventId: string,
  load: () => Promise<Session[]>,
): Promise<Session[]> {
  const known = lists.get(eventId);
  if (known) {
    return known;
  }
  const sessions = load();
  lists.set(eventId, sessions);
  return sessions;
}
"#;

const CACHE_TEST: &str = r#"import { expect, test, vi } from "vitest";
import { remember } from "../src/sessions/cache";

test("la liste est lue une seule fois", async () => {
  const load = vi.fn().mockResolvedValue([]);
  await remember("salon", load);
  await remember("salon", load);
  expect(load).toHaveBeenCalledTimes(1);
});
"#;
