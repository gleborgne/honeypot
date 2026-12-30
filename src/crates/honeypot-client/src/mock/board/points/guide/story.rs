//! The task of the guided review, as the mockups tell it: "Corriger le menu du téléphone". What its
//! points say, and which files each one changed.

use honeypot_core::batch::{BatchFacts, BatchId, BatchNote, BatchOutcome};
use honeypot_core::projection::{BatchEntry, FileCount, NoteRecord, TestResult, TestSource};
use honeypot_core::{FileChange, NoteLines, NoteSide, PlaceLines, ReviewNote};

use super::*;

pub(super) const REPO: &str = "honeypot-ui";
pub(super) const REVIEWER: &str = "Relecteur";
/// The points of the run that waits.
pub(super) const ASKED: [u64; 4] = [11, 12, 14, 16];
/// Those kept for a later batch, or for this review.
const KEPT: [u64; 2] = [15, 17];

/// `(text, answer)`. A point keeps its place as its number and as its id.
const TEXTS: [(&str, &str); 17] = [
    ("Le menu clignote à l'ouverture de la page", ""),
    ("Les icônes ne sont pas alignées", ""),
    ("Le nom du projet est coupé", ""),
    ("Le fond reste clair en thème sombre", ""),
    ("La recherche passe sous le menu", ""),
    ("Le menu s'ouvre trop lentement", ""),
    ("Le bouton est trop petit pour le doigt", ""),
    ("La page défile derrière le menu", ""),
    ("Le lien actif ne se voit pas", ""),
    ("Le menu garde l'ancien logo", ""),
    (
        "Le menu dépasse à droite",
        "le menu prend la largeur de l'écran.\n\nTest « tient sur 320 px »",
    ),
    (
        "La touche Échap ne ferme pas le menu",
        "Échap ferme le menu et rend le focus au bouton.\n\nTest « ferme avec Échap »",
    ),
    ("Le compteur de tâches ne bouge pas", ""),
    (
        "Le menu reste ouvert après un choix\n\nQuand je choisis une page, le menu doit se \
         fermer.\n\n![capture 1](attachments/capture-1.png)",
        "Le choix de la langue ferme aussi le menu.\n\nTest « ferme après la langue »",
    ),
    ("Le titre est coupé sur petit écran", ""),
    (
        "Le lecteur d'écran ne dit rien à l'ouverture",
        "le lecteur annonce « menu ouvert », puis le nombre de pages.\n\nTest « annonce \
         l'ouverture »",
    ),
    ("Le menu clignote", ""),
];

pub(super) const REFUSED: &str = "il reste ouvert si je choisis la langue.";

fn earlier_run() -> ExecutionId {
    ExecutionId::from(format!("{}-1", exec_id(TASK)))
}

/// The points as they are when the review opens.
pub(super) fn points(case: MockGuide) -> Points {
    let mut points = Points::default();
    if case == MockGuide::WithoutPoints {
        return points;
    }
    let (added, sent, said, now) = (6000, 1500, 600, 120);
    let [added, sent, said, now] = [added, sent, said, now].map(mock_ago);
    for (number, (text, _)) in (1..).zip(TEXTS) {
        let place = (number == 14).then(|| PointPlace::Code {
            repo: Some(REPO.into()),
            path: "src/menu.tsx".into(),
            revision: None,
            side: NoteSide::New,
            lines: PlaceLines { start: 61, end: 61 },
            excerpt: "onSelect={(page) => go(page)}".into(),
        });
        let id = points.add(added, text, false, place);
        debug_assert_eq!(id, number, "the id of a point of this story is its number");
    }
    // The batches before this one.
    let earlier = earlier_run();
    let before: Vec<u64> = (1..=17)
        .filter(|id| !ASKED.contains(id) && !KEPT.contains(id))
        .collect();
    points.submitted(added, before.clone(), &earlier);
    for id in before {
        points.says(added, id, (&earlier, "dev-1"), ItemStatus::Done, "Fait.");
        points.judged(added, id, true, None);
    }

    let run = exec_id(TASK);
    let dev = (&run, "dev-1");
    points.submitted(sent, ASKED.to_vec(), &run);
    let answer = |points: &mut Points, at, id: u64| {
        let (_, text) = TEXTS[id as usize - 1];
        points.says(at, id, dev, ItemStatus::Doing, "");
        points.says(at, id, dev, ItemStatus::Done, text);
    };
    match case {
        MockGuide::Again => {
            // Asked, answered, reviewed; then one point goes out again.
            let (first, reviewed) = (mock_ago(1400), mock_ago(ANSWERED + 60));
            for id in ASKED {
                answer(&mut points, first, id);
            }
            points.judged(reviewed, 11, true, None);
            points.judged(reviewed, 12, true, None);
            points.judged(reviewed, 14, false, Some(REFUSED.into()));
            points.submitted(mock_ago(ANSWERED), vec![14], &run);
            answer(&mut points, said, 14);
        }
        MockGuide::Approve => {
            for id in [11, 12, 14] {
                answer(&mut points, said, id);
                points.judged(now, id, true, None);
            }
            // The agent never answered the point 16.
        }
        _ => {
            for id in ASKED {
                answer(&mut points, said, id);
            }
            points.judged(now, 11, true, None);
        }
    }
    match case {
        // Only one point is left behind by the approval.
        MockGuide::Approve | MockGuide::Slow => {
            for id in KEPT {
                points.change(now, id, PointChange::Dropped { reason: None });
            }
        }
        MockGuide::Corrections => {
            points.promise(now, KEPT.to_vec(), Some(PointPromise::Review));
            let plan = PointPlace::Document {
                name: "plan".into(),
                version: 2,
                section: Some("Raccourcis".into()),
                excerpt: "Échap remplace l'ancien raccourci.".into(),
            };
            let text = "Les deux raccourcis doivent marcher.";
            let id = points.add(now, text, true, Some(plan));
            points.promise(now, vec![id], Some(PointPromise::Review));
            points.draft = draft();
        }
        _ => points.promise(now, vec![15], Some(PointPromise::NextBatch)),
    }
    if case == MockGuide::Redo {
        points.judged(now, 14, false, Some(REFUSED.into()));
    }
    points
}

fn draft() -> ReviewDraft {
    let note = |path: &str, line, code: &str, text: &str| ReviewNote {
        path: path.into(),
        lines: Some(NoteLines {
            side: NoteSide::New,
            start: line,
            end: line,
        }),
        code: code.into(),
        text: text.into(),
    };
    ReviewDraft {
        revision: 4,
        at: Some(mock_ago(60)),
        request: Some(RequestId::from(REQUEST)),
        message: "Garde l'ancien raccourci en plus du nouveau".into(),
        comments: vec![
            note(
                "src/menu.tsx",
                62,
                "    close();",
                "Ferme après la navigation, pas avant.",
            ),
            note(
                "src/menu.test.tsx",
                40,
                "  expect(menu()).toBeNull();",
                "Vérifie aussi le focus.",
            ),
            note(
                "src/layout.tsx",
                18,
                "  <Menu key={page} />",
                "Pourquoi cette clé ?",
            ),
        ],
    }
}

fn file(path: &str, added: u32, removed: u32) -> EditedFile {
    EditedFile {
        path: path.into(),
        from: None,
        change: match removed {
            0 => FileChange::Added,
            _ => FileChange::Modified,
        },
        added,
        removed,
    }
}

fn menu_test() -> EditedFile {
    EditedFile {
        change: FileChange::Modified,
        ..file("src/menu.test.tsx", 12, 0)
    }
}

/// What the last round of a point changed.
pub(super) fn files_of(case: MockGuide, id: u64) -> Vec<EditedFile> {
    match id {
        11 => vec![file("src/menu.css", 18, 9)],
        12 if case == MockGuide::Mixed => files_of(case, 14),
        12 => vec![file("src/menu.tsx", 9, 3)],
        14 => vec![file("src/menu.tsx", 6, 2), menu_test()],
        16 => vec![file("src/menu-announcer.tsx", 41, 0)],
        _ => Vec::new(),
    }
}

/// The files no point explains: those of the work itself, the tests, the generated ones.
pub(super) fn rest_of(case: MockGuide) -> [Vec<EditedFile>; 3] {
    let mut core = vec![file("src/layout.tsx", 12, 7)];
    let mut tests = vec![
        file("tests/phone.spec.ts", 34, 6),
        file("tests/screen-reader.spec.ts", 48, 0),
    ];
    let generated = vec![
        file("package-lock.json", 22, 4),
        file("src/__snapshots__/menu.test.tsx.snap", 15, 9),
    ];
    match case {
        // The second review shows only what moved since the first one.
        MockGuide::Again => return Default::default(),
        MockGuide::WithoutPoints => {
            core.extend([
                file("src/menu.tsx", 71, 22),
                file("src/menu.css", 18, 9),
                file("src/menu-announcer.tsx", 41, 0),
            ]);
            tests.push(menu_test());
        }
        _ => {}
    }
    [core, tests, generated]
}

/// The last batch, with the text of the concierge.
pub(super) fn batch(case: MockGuide) -> BatchEntry {
    let again = case == MockGuide::Again;
    let (number, minutes, count, text) = match again {
        true => (
            5,
            9,
            2,
            "Le menu se ferme aussi quand on choisit la langue.",
        ),
        false => (
            4,
            28,
            9,
            "Le menu s'ouvre et se ferme au doigt, au clavier et avec le lecteur d'écran.",
        ),
    };
    let ended = mock_ago(ENDED);
    let asked = match again {
        true => format!("Point 14 : {REFUSED}"),
        false => "Corrige les points 11, 12, 14 et 16".into(),
    };
    BatchEntry {
        batch: BatchId::new(&exec_id(TASK), u64::from(number) * 100),
        number,
        asked: vec![asked],
        started_at: mock_ago(ENDED + minutes * 60),
        ended_at: ended,
        outcome: BatchOutcome::Ended,
        facts: BatchFacts {
            files: Some(FileCount {
                count,
                exact: true,
                at: ended,
            }),
            tests: Some(TestResult {
                passed: true,
                count: Some(214),
                failed: Some(0),
                name: Some("npm test".into()),
                at: ended,
                source: TestSource::Declared,
                changes_since: 0,
            }),
            points: match (again, case) {
                (true, _) => vec![14],
                (false, MockGuide::WithoutPoints) => Vec::new(),
                (false, MockGuide::Approve) => vec![11, 12, 14],
                (false, _) => vec![11, 12, 14, 16],
            },
            agents: vec!["Dev".into(), REVIEWER.into()],
            ..BatchFacts::default()
        },
        last_words: None,
        note: Some(NoteRecord {
            note: BatchNote {
                focus: None,
                done: vec![text.into()],
                ..BatchNote::default()
            },
            by: Actor::Concierge,
            at: ended,
        }),
    }
}

/// The criteria of the task, with the points the reviewing agent tied to them.
pub(super) const CRITERIA: [(&str, &[u64]); 3] = [
    ("Le menu s'ouvre et se ferme au doigt.", &[11, 14]),
    ("Le menu s'ouvre et se ferme au clavier.", &[12]),
    ("Le lecteur d'écran dit ce qui se passe.", &[16]),
];

const MENU: &str = "\
diff --git a/src/menu.tsx b/src/menu.tsx
--- a/src/menu.tsx
+++ b/src/menu.tsx
@@ -56,9 +56,13 @@ export function Menu({ pages, languages }: Props) {
   return (
     <nav className=\"menu\" aria-label={t(\"menu\")}>
       <PageList
         pages={pages}
-        onSelect={(page) => go(page)}
+        onSelect={(page) => {
+          go(page);
+          close();
+        }}
       />
-      <LanguageList onSelect={setLanguage} />
+      <LanguageList languages={languages}
+        onSelect={(language) => { setLanguage(language); close(); }} />
     </nav>
   );
";

const MENU_TEST: &str = "\
diff --git a/src/menu.test.tsx b/src/menu.test.tsx
--- a/src/menu.test.tsx
+++ b/src/menu.test.tsx
@@ -34,3 +34,15 @@ describe(\"menu\", () => {
     expect(menu()).toBeVisible();
   });

+  it(\"ferme après une page\", async () => {
+    await open();
+    await user.click(page(\"Réglages\"));
+    expect(menu()).toBeNull();
+  });
+
+  it(\"ferme après la langue\", async () => {
+    await open();
+    await user.click(language(\"English\"));
+    expect(menu()).toBeNull();
+  });
+
";

/// The changes of these files, as Git writes them.
pub(super) fn diff_of(files: &[EditedFile]) -> DiffData {
    let of = |file: &EditedFile| {
        let known = [MENU, MENU_TEST].into_iter().find_map(|text| {
            let diff = crate::api::parse_diff(text).files.into_iter().next()?;
            let same = (&diff.path, diff.added, diff.removed);
            (same == (&file.path, file.added, file.removed)).then_some(diff)
        });
        let sample = || crate::mock::sample::sample_diff(&file.path, file.added, file.removed);
        DiffFile {
            repo: REPO.into(),
            ..known.unwrap_or_else(sample)
        }
    };
    DiffData {
        files: files.iter().map(of).collect(),
    }
}
