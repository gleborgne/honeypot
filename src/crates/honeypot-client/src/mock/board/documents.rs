//! The documents, their items and the notes of the demo.

use super::*;
use crate::mock::mock_ago;
use honeypot_core::{ItemCounts, ItemStatus};
use serde_json::json;

fn author(agent: &str) -> serde_json::Value {
    let label = big_agents()
        .into_iter()
        .find(|a| a.id == agent)
        .map(|a| (a.name.clone(), a.title(), a.status.is_live()));
    let (name, label, live) = label.unwrap_or_default();
    json!({ "by": "agent", "execution": big_exec(), "agent": agent, "name": name,
            "label": label, "live": live })
}

/// `(id, title, status, who did it, who verified it, last word)`
type ItemRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

pub(super) fn items(rows: &[ItemRow], minutes: i64) -> Vec<serde_json::Value> {
    rows.iter()
        .map(|&(id, title, status, doer, verifier, note)| {
            let mut log = Vec::new();
            let step = |by: &str, status: &str, text: &str, ago: i64| {
                json!({ "at": at(ago), "by": author(by), "status": status,
                        "text": (!text.is_empty()).then_some(text) })
            };
            if matches!(status, "doing" | "done" | "verified") {
                log.push(step(doer, "doing", "", minutes));
            }
            if matches!(status, "done" | "verified") {
                log.push(step(doer, "done", note, minutes - 20));
            }
            if status == "verified" {
                log.push(step(verifier, "verified", "", minutes - 30));
            }
            if status == "dropped" {
                log.push(step(doer, "dropped", note, minutes));
            }
            let done_by = matches!(status, "done" | "verified").then(|| author(doer));
            let agent = (!doer.is_empty()).then(|| author(doer));
            json!({ "id": id, "title": title, "status": status, "agent": agent,
                    "done_by": done_by, "log": log, "updated_at": at(minutes - 30) })
        })
        .collect()
}

pub(super) fn count(items: &[DocumentItem]) -> ItemCounts {
    let mut counts = ItemCounts {
        total: items.len(),
        ..Default::default()
    };
    for item in items {
        match item.status {
            ItemStatus::Todo => counts.todo += 1,
            ItemStatus::Doing => counts.doing += 1,
            ItemStatus::Done => counts.done += 1,
            ItemStatus::Verified => counts.verified += 1,
            ItemStatus::Dropped => counts.dropped += 1,
        }
    }
    counts
}

const AUDIT: &[ItemRow] = &[
    (
        "P1",
        "Les images sont trop lourdes",
        "verified",
        "lot-1",
        "lot-1-relecture",
        "Les images passent de 4,2 Mo à 900 Ko.",
    ),
    (
        "P2",
        "Les polices bloquent l'affichage",
        "done",
        "lot-2",
        "",
        "Le texte s'affiche tout de suite.",
    ),
    (
        "P3",
        "Tout le site se charge d'un coup",
        "verified",
        "lot-3",
        "lot-3-relecture",
        "Chaque page charge son propre code.",
    ),
    (
        "P4",
        "Des requêtes partent en double",
        "verified",
        "lot-4",
        "lot-4-relecture",
        "Deux requêtes sur trois ont disparu.",
    ),
    (
        "P5",
        "Les longues listes figent la page",
        "done",
        "lot-4-correction",
        "",
        "Seules les lignes visibles sont dessinées.",
    ),
    ("P6", "Le démarrage est lent", "doing", "lot-5", "", ""),
    (
        "P7",
        "Les sessions sont redemandées à chaque page",
        "doing",
        "lot-6",
        "",
        "",
    ),
    ("P8", "Du vieux code reste chargé", "todo", "", "", ""),
    (
        "P9",
        "Les animations du menu",
        "dropped",
        "decoupage",
        "",
        "Gain trop petit pour se voir.",
    ),
];

const LOTS: &[ItemRow] = &[
    (
        "L1",
        "Alléger les images",
        "verified",
        "lot-1",
        "lot-1-relecture",
        "",
    ),
    (
        "L2",
        "Charger les polices sans bloquer",
        "done",
        "lot-2",
        "",
        "",
    ),
    (
        "L3",
        "Découper le code par page",
        "verified",
        "lot-3",
        "lot-3-relecture",
        "",
    ),
    (
        "L4",
        "Supprimer les requêtes en double",
        "verified",
        "lot-4",
        "lot-4-relecture",
        "",
    ),
    ("L5", "Accélérer le démarrage", "doing", "lot-5", "", ""),
    (
        "L6",
        "Garder les sessions en mémoire",
        "doing",
        "lot-6",
        "",
        "",
    ),
    ("L7", "Retirer le vieux code", "todo", "", "", ""),
];

/// The summary a finished task leaves.
pub(super) fn outcome(card: &TaskCard) -> Option<DocumentDetail> {
    if card.status != Some(ExecutionStatus::Succeeded) {
        return None;
    }
    let by = json!({ "by": "agent", "execution": crate::mock::exec_id(card.id.as_str()),
                     "agent": "dev-1", "name": "dev" });
    let when = card
        .activity
        .last_event_at
        .unwrap_or_else(|| mock_ago(3600));
    Some(read(json!({
        "name": "summary", "kind": "report", "title": "Résumé", "version": 1,
        "summary": "Le travail est fini et les tests passent.",
        "author": by, "updated_by": by, "created_at": when, "updated_at": when,
        "shown_version": 1,
        "text": "# Résumé\n\nLe travail est fini et les tests passent.\n\n\
                 ## Ce qui a changé\n\n\
                 - **Affichage :** la page suit le thème du système.\n\
                 - **Réglages :** un choix clair, sombre ou automatique.\n\
                 - **Tests :** 12 ajoutés, tous verts.\n\n\
                 ## À savoir\n\n\
                 Le logo n'a pas de version sombre : il reste sur fond blanc.\n",
    })))
}

pub(super) fn sample_documents() -> Vec<DocumentDetail> {
    let document = |name: &str,
                    kind: &str,
                    title: &str,
                    summary: &str,
                    by: &str,
                    minutes: i64,
                    rows: &[ItemRow],
                    text: &str| {
        let mut doc: DocumentDetail = read(json!({
            "name": name, "kind": kind, "title": title, "summary": summary, "version": 1,
            "author": author(by), "updated_by": author(by), "created_at": at(minutes),
            "updated_at": at(minutes), "shown_version": 1, "text": text,
            "items": items(rows, minutes.min(200)),
        }));
        doc.summary.counts = count(&doc.items);
        doc
    };
    vec![
        document(
            "audit-performance",
            "audit",
            "Audit de performance",
            "9 points. Les images et le démarrage pèsent le plus.",
            "audit",
            YESTERDAY,
            AUDIT,
            "# Audit de performance\n\nJ'ai mesuré la page programme sur un téléphone moyen. Elle \
             met **6,8 secondes** à s'afficher. L'objectif est de passer sous 2,5 secondes.\n\n\
             ## Ce qui pèse le plus\n\n\
             - Les images : 4,2 Mo, soit deux tiers de la page.\n\
             - Le démarrage : tout le code part avant le premier affichage.\n\
             - Les requêtes : trois appels pour la même liste, dans `src/sessions/loader.ts:12`.\n\n\
             ```mermaid\npie title Poids de la page (Mo)\n  \"Images\" : 4.2\n  \
             \"Code\" : 1.6\n  \"Reste\" : 0.5\n```\n\n\
             ![Le menu après le changement](pictures/0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a0a.png)\n\n\
             ```diff\n <Page>\n-  <Menu />\n+  <Menu lazy />\n </Page>\n```\n\n\
             | Lot | Fichier | Avant | Après | Preuve |\n|---|---|---|---|---|\n\
             | Images | src/images/loader.ts | 4,2 Mo | 0,9 Mo | 12 tests passés |\n\n\
             ## Comment j'ai mesuré\n\n\
             Cinq chargements de suite, cache vidé, et je garde la valeur du milieu.\n",
        ),
        document(
            "plan-lots",
            "plan",
            "Plan des 7 lots",
            "Un lot par sujet. Les lots 5 et 6 avancent en même temps.",
            "decoupage",
            YESTERDAY - 30,
            LOTS,
            "# Plan des 7 lots\n\nChaque lot a son worktree. Un autre agent relit le lot avant la \
             fusion.\n",
        ),
        document(
            "compte-rendu-lot-4",
            "report",
            "Compte rendu du lot 4",
            "Deux requêtes sur trois ont disparu de la page programme.",
            "lot-4-correction",
            124,
            &[],
            "# Compte rendu du lot 4\n\nLa page programme demandait trois fois la même liste. Elle \
             la demande maintenant une fois.\n\nLa relecture a trouvé une erreur : la liste \
             restait vide après un changement de langue. C'est corrigé, avec un test.\n",
        ),
    ]
}

pub(super) fn sample_notes() -> Vec<TaskNote> {
    let note = |topic: &str, minutes: i64, text: &str| TaskNote {
        topic: topic.into(),
        updated_at: Some(mock_ago(minutes * 60)),
        text: text.into(),
    };
    vec![
        note(
            "mesures",
            40,
            "- Avant : 6,8 s (page programme, téléphone moyen).\n- Après le lot 4 : 3,9 s.\n",
        ),
        note(
            "pieges",
            95,
            "Les tests de sessions lisent l'heure du poste : lance-les avec `TZ=UTC`.\n",
        ),
        note(
            "commandes",
            250,
            "`npm run mesure -- programme` donne le temps d'affichage.\n",
        ),
    ]
}
