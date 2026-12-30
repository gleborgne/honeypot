//! The logbooks of the demo, one task per state the screens must tell apart: a note of the
//! concierge, one of the human, interrupted work, a batch in progress after a noted one, a finished
//! task, a note being written, a note refused, no budget left, a text from outside, a concierge
//! turned off, and more batches than what is given.

use std::collections::HashMap;

use honeypot_core::batch::{
    BatchDocument, BatchFacts, BatchId, BatchItems, BatchNote, BatchOutcome, Quote,
};
use honeypot_core::projection::{
    BatchEntry, FileCount, NoteRecord, Standing, TestResult, TestSource,
};
use honeypot_core::{Actor, DocumentKind, TaskId};
use jiff::Timestamp;

use super::board::BIG_TASK;
use super::{MockClient, exec_id, mock_ago};
use crate::{
    ClientError, ClientResult, Logbook, LogbookClient, PullRequestText, SplitText, WhatHappened,
};

pub(super) type Demo = HashMap<TaskId, Logbook>;

fn ago(minutes: i64) -> Timestamp {
    mock_ago(minutes * 60)
}

/// `started` and `ended`: minutes ago.
fn entry(task: &str, number: u32, asked: &str, (started, ended): (i64, i64)) -> BatchEntry {
    BatchEntry {
        batch: BatchId::new(&exec_id(task), u64::from(number) * 100),
        number,
        asked: vec![asked.into()],
        started_at: ago(started),
        ended_at: ago(ended),
        outcome: BatchOutcome::Ended,
        facts: BatchFacts::default(),
        last_words: None,
        note: None,
    }
}

fn said(task: &str, (agent, label): (&str, &str), text: &str, minutes: i64) -> Option<Quote> {
    Some(Quote {
        text: text.into(),
        execution: exec_id(task),
        agent: agent.into(),
        label: Some(label.into()),
        at: ago(minutes),
    })
}

fn files(count: u32, exact: bool, minutes: i64) -> Option<FileCount> {
    Some(FileCount {
        count,
        exact,
        at: ago(minutes),
    })
}

fn tests(count: u32, failed: u32, minutes: i64) -> Option<TestResult> {
    Some(TestResult {
        passed: failed == 0,
        count: Some(count),
        failed: Some(failed),
        name: Some("npm test".into()),
        at: ago(minutes),
        source: TestSource::Declared,
        changes_since: 0,
    })
}

fn document(name: &str, version: u32, kind: DocumentKind, title: &str) -> BatchDocument {
    BatchDocument {
        name: name.into(),
        version,
        kind,
        title: title.into(),
    }
}

fn lines(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|&text| text.to_owned()).collect()
}

fn note(by: Actor, minutes: i64, parts: [&[&str]; 3], now: &str) -> Option<NoteRecord> {
    let [done, left, decide] = parts.map(lines);
    Some(NoteRecord {
        note: BatchNote {
            focus: None,
            done,
            left,
            decide,
            now: Some(now.into()),
        },
        by,
        at: ago(minutes),
    })
}

fn logbook(entries: Vec<BatchEntry>) -> Logbook {
    let mut logbook = Logbook {
        entries,
        ..Logbook::default()
    };
    logbook.stand();
    logbook
}

impl Logbook {
    /// Where the task stands: the latest batch whose note says it.
    fn stand(&mut self) {
        self.standing = self.entries.iter().rev().find_map(|entry| {
            let record = entry.note.as_ref()?;
            Some(Standing {
                text: record.note.now.clone()?,
                by: record.by.clone(),
                at: record.at,
                batch: entry.batch.clone(),
            })
        });
    }
}

/// Notes of the concierge, and one the human wrote again.
fn big() -> Logbook {
    let audit = BatchEntry {
        facts: BatchFacts {
            documents: vec![document(
                "audit-performance",
                1,
                DocumentKind::Audit,
                "Audit de performance",
            )],
            agents: lines(&["Audit"]),
            ..BatchFacts::default()
        },
        note: note(
            Actor::Concierge,
            1319,
            [
                &[
                    "La page programme est mesurée sur un téléphone moyen.",
                    "Les images et le démarrage pèsent le plus.",
                ],
                &[],
                &[],
            ],
            "L'audit est prêt, rien n'est encore corrigé.",
        ),
        ..entry(
            BIG_TASK,
            1,
            "Fais un audit de performance de la page programme",
            (1380, 1320),
        )
    };
    let plan = BatchEntry {
        facts: BatchFacts {
            documents: vec![document(
                "plan-lots",
                1,
                DocumentKind::Plan,
                "Plan des 7 lots",
            )],
            agents: lines(&["Découpage"]),
            ..BatchFacts::default()
        },
        note: note(
            Actor::Human,
            1200,
            [
                &["Le travail est coupé en 7 lots. On garde les images pour la fin."],
                &["Les lots 5 et 6 avancent en même temps."],
                &[],
            ],
            "Le plan est validé, on peut lancer les lots.",
        ),
        ..entry(BIG_TASK, 2, "Découpe ça en lots", (1310, 1290))
    };
    let lots = BatchEntry {
        facts: BatchFacts {
            files: files(14, false, 124),
            tests: tests(212, 0, 126),
            documents: vec![document(
                "compte-rendu-lot-4",
                1,
                DocumentKind::Report,
                "Compte rendu du lot 4",
            )],
            points: vec![2],
            items: vec![BatchItems {
                document: "audit-performance".into(),
                count: 3,
            }],
            agents: lines(&["Lot 4", "Relecture du lot 4"]),
            ..BatchFacts::default()
        },
        last_words: said(
            BIG_TASK,
            ("lot-4-correction", "Lot 4"),
            "Le lot 4 est fini et relu. Pour le lot 5, faut-il garder les données en mémoire ou \
             dans Redis ?",
            124,
        ),
        note: note(
            Actor::Concierge,
            123,
            [
                &[
                    "La page programme ne demande plus trois fois la même liste.",
                    "La liste ne reste plus vide après un changement de langue.",
                ],
                &["Les lots 5 et 6."],
                &["Faut-il garder les données en mémoire ou dans Redis ?"],
            ],
            "Le lot 4 est fini, le lot 5 attend ta réponse.",
        ),
        ..entry(BIG_TASK, 3, "Lance les lots", (240, 124))
    };
    logbook(vec![audit, plan, lots])
}

/// Cut by the quota.
fn interrupted() -> Logbook {
    let cut = BatchEntry {
        outcome: BatchOutcome::Interrupted,
        facts: BatchFacts {
            files: files(3, true, 9),
            agents: lines(&["Dev"]),
            ..BatchFacts::default()
        },
        last_words: said(
            "t-quota",
            ("dev-1", "Dev"),
            "Je passe à la reprise après une pause.",
            9,
        ),
        note: note(
            Actor::Concierge,
            8,
            [
                &["La pause se voit dans la liste des tâches."],
                &["La reprise après une pause n'est pas finie."],
                &[],
            ],
            "Le travail a été interrompu avant la fin.",
        ),
        ..entry("t-quota", 1, "Affiche les pauses de quota", (35, 9))
    };
    logbook(vec![cut])
}

/// One batch without a note.
fn bare(task: &str, asked: &str, agent: &str, words: &str, ended: i64) -> Logbook {
    logbook(vec![BatchEntry {
        facts: BatchFacts {
            files: files(4, true, ended),
            tests: tests(58, 0, ended + 1),
            agents: lines(&[agent]),
            ..BatchFacts::default()
        },
        last_words: said(task, ("dev-1", agent), words, ended),
        ..entry(task, 1, asked, (ended + 20, ended))
    }])
}

/// The work an agent reviews: finished nine minutes ago, noted, its tests run after the last
/// change.
pub(super) fn reviewed(task: &str) -> Logbook {
    let now = "La page montre les intervenants. La recherche marche par nom et par société.";
    logbook(vec![BatchEntry {
        facts: BatchFacts {
            files: files(4, true, 9),
            tests: tests(96, 0, 9),
            agents: lines(&["Dev"]),
            ..BatchFacts::default()
        },
        last_words: said(task, ("dev-1", "Dev"), now, 9),
        note: note(Actor::Concierge, 9, [&[], &[], &[]], now),
        ..entry(task, 2, "ajoute la recherche", (81, 9))
    }])
}

/// Older batches are not given, and a file nobody uses is left.
fn long() -> Logbook {
    let task = "t-journal";
    let first = BatchEntry {
        facts: BatchFacts {
            files: files(2, false, 90),
            tests: tests(40, 2, 91),
            agents: lines(&["Dev"]),
            ..BatchFacts::default()
        },
        note: note(
            Actor::Concierge,
            89,
            [
                &["Le journal s'ouvre plus vite."],
                &["Deux cas ne marchent pas encore."],
                &[],
            ],
            "Le journal est plus rapide, il reste deux cas.",
        ),
        ..entry(task, 4, "Accélère l'ouverture du journal", (120, 90))
    };
    let last = BatchEntry {
        facts: BatchFacts {
            files: files(5, false, 48),
            tests: tests(42, 0, 49),
            agents: lines(&["Dev"]),
            orphans: lines(&["notes-journal.md"]),
            ..BatchFacts::default()
        },
        note: note(
            Actor::Concierge,
            47,
            [&["Les deux derniers cas marchent."], &[], &[]],
            "Le travail est fini, il attend ta relecture.",
        ),
        ..entry(task, 5, "Corrige les deux cas", (60, 48))
    };
    Logbook {
        more: 3,
        ..logbook(vec![first, last])
    }
}

/// A batch is noted, the next one is in progress.
fn going_on() -> Logbook {
    let task = "t-azure";
    let list = BatchEntry {
        facts: BatchFacts {
            files: files(4, true, 25),
            tests: tests(209, 0, 26),
            agents: lines(&["Dev"]),
            ..BatchFacts::default()
        },
        last_words: said(
            task,
            ("dev-1", "Dev"),
            "La liste des tickets se charge.",
            24,
        ),
        note: note(
            Actor::Concierge,
            23,
            [
                &["La liste des tickets se charge."],
                &["La lecture d'un ticket et ses champs."],
                &[],
            ],
            "La liste des tickets se charge, la lecture d'un ticket reste à écrire.",
        ),
        ..entry(task, 1, "Importe la liste des tickets", (41, 24))
    };
    logbook(vec![list])
}

/// The task is over and nothing is left.
fn finished() -> Logbook {
    let task = "t-webhook";
    let fix = BatchEntry {
        facts: BatchFacts {
            files: files(2, true, 26),
            tests: tests(134, 0, 27),
            documents: vec![document("summary", 1, DocumentKind::Report, "Résumé")],
            agents: lines(&["Dev"]),
            orphans: lines(&["notes/reprises.md", "notes/signature-du-webhook.md"]),
            ..BatchFacts::default()
        },
        last_words: said(
            task,
            ("dev-1", "Dev"),
            "Le webhook part à chaque inscription. Il réessaie 3 fois en cas d'erreur.",
            26,
        ),
        note: note(
            Actor::Concierge,
            24,
            [
                &[
                    "Le webhook part à chaque inscription.",
                    "Il réessaie 3 fois en cas d'erreur.",
                ],
                &[],
                &[],
            ],
            "Le webhook part à chaque inscription, rien ne reste à faire.",
        ),
        ..entry(
            task,
            1,
            "Préviens le site du client à chaque inscription",
            (75, 25),
        )
    };
    logbook(vec![fix])
}

pub(super) fn sample_logbooks() -> Demo {
    let unavailable = |why: &str, logbook: Logbook| Logbook {
        note_unavailable: Some(why.into()),
        ..logbook
    };
    let mut writing = bare(
        "t-csv",
        "Ajoute l'export CSV",
        "Dev",
        "L'export CSV est prêt. Je continue avec les accents.",
        6,
    );
    writing.writing = writing.entries.iter().map(|e| e.batch.clone()).collect();
    let theme = bare(
        "t-theme",
        "Ajoute un thème sombre",
        "Dev",
        "Le thème sombre suit le réglage du système.",
        25,
    );
    let mails = bare(
        "t-mails",
        "Traite la demande du ticket",
        "Dev",
        "Les mails partent dans la langue du destinataire.",
        6,
    );
    let sync = bare(
        "t-sync",
        "Répare la synchronisation",
        "Dev",
        "La synchronisation reprend après une coupure.",
        95,
    );
    let cache = bare(
        "t-cache",
        "Vide le cache des projections",
        "Dev",
        "Le cache se vide, mais deux tests ne passent plus.",
        12,
    );
    let all = [
        (BIG_TASK, big()),
        ("t-azure", going_on()),
        ("t-webhook", finished()),
        ("t-quota", interrupted()),
        ("t-journal", long()),
        ("t-csv", writing),
        // Its note was refused: only the facts and the words of the agent.
        ("t-sync", sync),
        ("t-theme", unavailable("budget", theme)),
        ("t-mails", unavailable("external_content", mails)),
        ("t-cache", unavailable("off", cache)),
    ];
    all.into_iter()
        .map(|(task, logbook)| (TaskId::from(task), logbook))
        .collect()
}

impl MockClient {
    /// The concierge answers for this task, or says why not.
    fn concierge_of(&self, task: &TaskId) -> ClientResult<()> {
        let logbook = self.logbook(task)?;
        match logbook.note_unavailable {
            Some(why) => Err(ClientError::ConciergeUnavailable(why)),
            None => Ok(()),
        }
    }

    fn note_batch(
        &self,
        task: &TaskId,
        batch: &BatchId,
        write: impl FnOnce(&BatchEntry) -> ClientResult<NoteRecord>,
    ) -> ClientResult<BatchEntry> {
        let mut state = self.lock();
        let logbook = state.logbooks.get_mut(task);
        let logbook = logbook.ok_or_else(|| ClientError::NotFound(task.to_string()))?;
        let mut entries = logbook.entries.iter_mut();
        let entry = entries
            .find(|e| e.batch == *batch)
            .ok_or_else(|| ClientError::NotFound(batch.to_string()))?;
        entry.note = Some(write(entry)?);
        let entry = entry.clone();
        logbook.writing.retain(|b| b != batch);
        logbook.stand();
        state.changed();
        Ok(entry)
    }
}

impl LogbookClient for MockClient {
    fn logbook(&self, task: &TaskId) -> ClientResult<Logbook> {
        Ok(self.lock().logbooks.get(task).cloned().unwrap_or_default())
    }

    fn write_note(
        &self,
        task: &TaskId,
        batch: &BatchId,
        note: &BatchNote,
    ) -> ClientResult<BatchEntry> {
        self.note_batch(task, batch, |_| {
            Ok(NoteRecord {
                note: note.clone(),
                by: Actor::Human,
                at: Timestamp::now(),
            })
        })
    }

    fn redo_note(&self, task: &TaskId, batch: &BatchId, force: bool) -> ClientResult<BatchEntry> {
        self.concierge_of(task)?;
        self.note_batch(task, batch, |entry| {
            if !force && entry.note.as_ref().is_some_and(|n| n.by == Actor::Human) {
                return Err(ClientError::Api {
                    code: "edited_by_human".into(),
                    message: "the user wrote this note".into(),
                });
            }
            let done = entry.last_words.as_ref().map(|said| said.text.clone());
            Ok(NoteRecord {
                note: BatchNote {
                    focus: None,
                    done: done.into_iter().collect(),
                    now: Some("La fiche vient d'être refaite.".into()),
                    ..BatchNote::default()
                },
                by: Actor::Concierge,
                at: Timestamp::now(),
            })
        })
    }

    fn what_happened(&self, since: Option<Timestamp>) -> ClientResult<WhatHappened> {
        let mark = self.lock().visit.mark;
        Ok(WhatHappened {
            since: since.unwrap_or(mark),
            lines: lines(&[
                "« Refacto perf, vague 2 » attend ta réponse sur le lot 5.",
                "Le travail sur les pauses de quota a été interrompu avant la fin.",
                "Le journal est plus rapide et attend ta relecture.",
            ]),
            tasks: [BIG_TASK, "t-quota", "t-journal"]
                .map(TaskId::from)
                .to_vec(),
            left_out: 1,
        })
    }

    fn explain_versions(
        &self,
        task: &TaskId,
        _document: &str,
        from: u32,
        to: u32,
    ) -> ClientResult<Option<String>> {
        self.concierge_of(task)?;
        Ok((from != to).then(|| {
            "Le lecteur d'écran passe avant les animations, et l'étape « tactile » est retirée."
                .to_owned()
        }))
    }

    /// The demo cuts at the lines, not at the ideas.
    fn split_into_points(&self, task: &TaskId, text: &str) -> ClientResult<SplitText> {
        self.concierge_of(task)?;
        let points = text
            .lines()
            .map(|l| l.trim_start_matches(['-', '*', ' ', '\t']).trim_end())
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        Ok(SplitText { points, dropped: 0 })
    }

    fn pull_request_text(
        &self,
        task: &TaskId,
        language: &str,
        _again: bool,
    ) -> ClientResult<PullRequestText> {
        self.concierge_of(task)?;
        if self.logbook(task)?.entries.is_empty() {
            return Err(ClientError::Api {
                code: "empty_logbook".into(),
                message: "the logbook of the task is empty".into(),
            });
        }
        let text = |title: &str, body: &str| PullRequestText {
            title: title.into(),
            body: body.into(),
        };
        let webhook = task.as_str() == "t-webhook";
        if language == "en" {
            return Ok(if webhook {
                text(
                    "Tell the customer's site about each registration",
                    "- A webhook leaves at each registration.\n\
                     - When it fails, it tries again 3 times.\n",
                )
            } else {
                text(
                    "Programme page: fewer requests at the start",
                    "- The page no longer asks three times for the same list.\n\
                     - The list no longer stays empty after a change of language.\n\n\
                     - [ ] Batches 5 and 6 are still to do.\n",
                )
            });
        }
        if webhook {
            return Ok(PullRequestText {
                title: "Prévenir le site du client à chaque inscription".into(),
                body: "- Un webhook part à chaque inscription.\n\
                       - En cas d'erreur, il réessaie 3 fois.\n"
                    .into(),
            });
        }
        Ok(PullRequestText {
            title: "Page programme : moins de requêtes au démarrage".into(),
            body: "- La page ne demande plus trois fois la même liste.\n\
                   - La liste ne reste plus vide après un changement de langue.\n\n\
                   - [ ] Les lots 5 et 6 restent à faire.\n"
                .into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardClient;
    use crate::service::ServiceClient;

    #[test]
    fn a_logbook_quote_opens_the_corresponding_demo_transcript() {
        let client = MockClient::new();
        let book = client.logbook(&TaskId::from("t-mails")).unwrap();
        let said = book.entries[0].last_words.as_ref().unwrap();
        let transcript = client.transcript(&said.execution, &said.agent).unwrap();
        assert_eq!(transcript.entries[0].ts, said.at);
    }

    #[test]
    fn the_demo_shows_every_state_of_a_logbook() {
        let client = MockClient::new();
        let of = |task: &str| client.logbook(&TaskId::from(task)).unwrap();
        let by = |logbook: &Logbook| -> Vec<Option<Actor>> {
            let notes = logbook.entries.iter().map(|e| e.note.as_ref());
            notes.map(|n| n.map(|n| n.by.clone())).collect()
        };
        let big = of(BIG_TASK);
        let (concierge, human) = (Some(Actor::Concierge), Some(Actor::Human));
        assert_eq!(by(&big), [concierge.clone(), human, concierge]);
        assert_eq!(big.standing.unwrap().batch, big.entries[2].batch);
        assert_eq!(of("t-quota").entries[0].outcome, BatchOutcome::Interrupted);
        assert_eq!(of("t-csv").writing.len(), 1);
        assert_eq!(by(&of("t-sync")), [None]);
        assert_eq!(of("t-journal").more, 3);
        assert_eq!(of("t-theme").note_unavailable.as_deref(), Some("budget"));
        assert_eq!(of("t-cache").note_unavailable.as_deref(), Some("off"));
        assert!(of("t-webhook").standing.is_some());
        let noted = of("t-azure").entries;
        let thread = client.thread(&TaskId::from("t-azure")).unwrap().entries;
        assert!(thread.last().unwrap().ts > noted[0].ended_at);
        assert_eq!(of("t-docs"), Logbook::default());
    }

    #[test]
    fn a_note_of_the_human_is_redone_only_on_purpose() {
        let client = MockClient::new();
        let task = TaskId::from(BIG_TASK);
        let batch = client.logbook(&task).unwrap().entries[2].batch.clone();
        let mine = BatchNote {
            focus: None,
            done: lines(&["À moi."]),
            now: Some("Fini.".into()),
            ..BatchNote::default()
        };
        client.write_note(&task, &batch, &mine).unwrap();
        assert_eq!(
            client.logbook(&task).unwrap().standing.unwrap().text,
            "Fini."
        );
        let refused = client.redo_note(&task, &batch, false);
        assert!(matches!(refused, Err(ClientError::Api { code, .. }) if code == "edited_by_human"));
        let redone = client.redo_note(&task, &batch, true).unwrap();
        assert_eq!(redone.note.unwrap().by, Actor::Concierge);
        let theme = TaskId::from("t-theme");
        let batch = client.logbook(&theme).unwrap().entries[0].batch.clone();
        let off = client.redo_note(&theme, &batch, false);
        assert_eq!(off, Err(ClientError::ConciergeUnavailable("budget".into())));
    }

    #[test]
    fn a_concierge_turned_on_writes_again() {
        let client = MockClient::new();
        let why = |task: &str| {
            let logbook = client.logbook(&TaskId::from(task)).unwrap();
            logbook.note_unavailable
        };
        let mut settings = client.concierge_settings().unwrap();
        settings.enabled = true;
        client.save_concierge_settings(settings).unwrap();
        assert_eq!(why("t-cache"), None);
        assert_eq!(why("t-theme").as_deref(), Some("budget"));
    }
}
