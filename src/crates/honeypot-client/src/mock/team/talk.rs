//! What the agents of the team said, and the plan they share: a row of the timeline opens the
//! first, the bar of the offer opens the second.

use honeypot_core::projection::{TranscriptEntry, TranscriptItem};
use honeypot_core::{Actor, AgentRef, MessageDelivery};
use serde_json::json;

use super::*;
use crate::board::DocumentDetail;

const PLAN: &str = "# Page des intervenants

Les visiteurs trouvent un intervenant en tapant son nom, puis ouvrent sa fiche.

1. **Service :** lire les intervenants et les trier par nom.
2. **Écran :** la liste.
3. **Écran :** la recherche.
4. **Textes :** le français et l'anglais.
5. **Écran :** la fiche d'un intervenant.

## Fichiers

- `src/Speakers.tsx` et `src/Card.tsx` pour l'écran.
- `api/speakers.cs` pour la lecture.
- `fr.json` et `en.json` pour les textes.
";

/// The document `team_proposal` names.
pub(super) fn plan_document() -> DocumentDetail {
    let by = json!({ "by": "agent", "execution": exec_id(TASK), "agent": LEAD, "name": "dev" });
    let when = minutes(38);
    serde_json::from_value(json!({
        "name": "plan", "kind": "plan", "title": "Page des intervenants", "version": 1,
        "summary": "Cinq étapes, trois parties qui avancent en même temps.",
        "author": by, "updated_by": by, "created_at": when, "updated_at": when,
        "shown_version": 1, "text": PLAN,
    }))
    .expect("demo data")
}

/// By agent id: its order, then what it did.
pub(super) fn talks() -> Vec<(String, Vec<TranscriptEntry>)> {
    let lead = said(
        38,
        "Je partage le plan entre trois agents : l'écran, le service et les textes.",
    );
    let told = |id: &str, order: &str, edited: &str, words: &str| {
        let entries = vec![asked(34, order), edit(33, edited), said(32, words)];
        (id.to_owned(), numbered(entries))
    };
    vec![
        (LEAD.to_owned(), numbered(vec![lead])),
        told(
            SCREEN,
            "Fais la liste, la recherche et la fiche d'un intervenant (étapes 2, 3 et 5).",
            FILE,
            "La liste est branchée. Je passe à la recherche.",
        ),
        told(
            SERVICE,
            "Fais la lecture et le tri des intervenants (étape 1).",
            "api/speakers.cs",
            "La lecture répond. J'ajoute le tri par nom.",
        ),
        told(
            WORDS,
            "Écris les textes en français et en anglais (étape 4).",
            "fr.json",
            "Les 42 textes sont écrits dans les deux langues.",
        ),
    ]
}

fn entry(minutes_ago: i64, item: TranscriptItem) -> TranscriptEntry {
    TranscriptEntry {
        seq: 0,
        ts: minutes(minutes_ago),
        item,
    }
}

fn numbered(mut entries: Vec<TranscriptEntry>) -> Vec<TranscriptEntry> {
    for (entry, seq) in entries.iter_mut().zip(1..) {
        entry.seq = seq;
    }
    entries
}

fn asked(minutes_ago: i64, text: &str) -> TranscriptEntry {
    let from = Actor::Agent(AgentRef {
        execution: exec_id(TASK),
        agent: LEAD.into(),
    });
    let item = TranscriptItem::HumanMessage {
        id: "m1".into(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: MessageDelivery::Immediate,
        delivered: true,
        from,
    };
    entry(minutes_ago, item)
}

fn said(minutes_ago: i64, text: &str) -> TranscriptEntry {
    entry(
        minutes_ago,
        TranscriptItem::AgentMessage { text: text.into() },
    )
}

fn edit(minutes_ago: i64, file: &str) -> TranscriptEntry {
    let item = TranscriptItem::ToolCall {
        call_id: None,
        tool: "Edit".into(),
        input: json!({ "file_path": file, "old_string": "", "new_string": "…" }),
        output: Some("The file was updated.".into()),
        is_error: false,
        ended_at: Some(minutes(minutes_ago)),
        attachments: Vec::new(),
    };
    entry(minutes_ago, item)
}
