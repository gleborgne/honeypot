//! The review of the human on the task a reviewer read: the changes hold every place its remarks
//! name.

use honeypot_core::TaskId;

use crate::mock::{MockClient, sample::sample_diff};
use crate::*;

use super::{CRITERIA, REPO, TASK};

const SEARCH: &str = "diff --git a/src/search.ts b/src/search.ts
--- a/src/search.ts
+++ b/src/search.ts
@@ -20,6 +20,18 @@
 import type { Speaker } from \"./types\";

 export function normalize(text: string): string {
   return text.trim().toLowerCase();
 }

+/** The speakers whose name or company holds the words. */
+export function searchSpeakers(speakers: Speaker[], words: string): Speaker[] {
+  const wanted = normalize(words);
+  if (!wanted) return speakers;
+  const holds = (text: string) =>
+    normalize(text).includes(wanted);
+  return speakers.filter(
+    (speaker) => holds(speaker.name) || holds(speaker.company),
+  );
+}
+
+export const SEARCH_DELAY_MS = 200;
";

const PAGE: &str = "diff --git a/src/Speakers.tsx b/src/Speakers.tsx
--- a/src/Speakers.tsx
+++ b/src/Speakers.tsx
@@ -80,8 +80,26 @@
 export function Speakers({ event }: Props) {
   const [words, setWords] = useState(\"\");
   const speakers = useSpeakers(event);
+  const [found, setFound] = useState<Speaker[]>([]);

+  // The list follows what is typed.
+  useEffect(() => {
+    const wait = setTimeout(() => {
+      setFound([]);
+      setFound(searchSpeakers(speakers, words));
+    }, SEARCH_DELAY_MS);
+    return () => clearTimeout(wait);
+  }, [speakers, words]);
+
   return (
     <Page title={t(\"speakers.title\")}>
+      <SearchField
+        label={t(\"speakers.search\")}
+        value={words}
+        onChange={setWords}
+      />
+      {found.length === 0 && (
+        <p>No result</p>
+      )}
       <Grid items={found} />
     </Page>
";

/// The other files of the work, with their added and removed lines.
const OTHERS: [(&str, u32, u32); 10] = [
    ("src/SpeakerCard.tsx", 34, 0),
    ("src/SpeakerPhoto.tsx", 18, 0),
    ("src/SearchField.tsx", 26, 4),
    ("src/useSpeakers.ts", 22, 0),
    ("src/routes.tsx", 6, 1),
    ("src/menu.ts", 3, 0),
    ("src/types.ts", 9, 0),
    ("locales/fr.json", 7, 0),
    ("locales/en.json", 6, 0),
    ("tests/search.spec.ts", 28, 0),
];

fn diff() -> DiffData {
    let texts = [SEARCH, PAGE].into_iter();
    let written = texts.flat_map(|text| crate::api::parse_diff(text).files);
    let others = OTHERS.map(|(path, added, removed)| sample_diff(path, added, removed));
    let files = written.chain(others).map(|file| DiffFile {
        repo: REPO.into(),
        ..file
    });
    DiffData {
        files: files.collect(),
    }
}

impl MockClient {
    /// The changes of the run the reviewer read. Any other run keeps its own.
    pub(in crate::mock) fn agent_review_diff(&self, execution: &ExecutionId) -> Option<DiffData> {
        let state = self.lock();
        let review = state.agent_review.of(&TaskId::from(TASK))?;
        (review.reviewed == *execution).then(diff)
    }
}

/// `view`, with what this task holds. Any other task keeps its own.
pub(in crate::mock) fn review_view(view: ReviewView) -> ReviewView {
    if view.task.as_str() != TASK {
        return view;
    }
    let criterion = |text: &str| CriterionView {
        text: text.into(),
        proof: Proof::ToVerify,
        checked: false,
        comment: None,
    };
    ReviewView {
        summary_md: "La page montre les intervenants. La recherche marche par nom et par société."
            .into(),
        verdict: None,
        criteria: CRITERIA.map(criterion).into(),
        worktrees: vec![Worktree {
            repo: REPO.into(),
            branch: Some("honeypot/page-des-intervenants".into()),
            path: "C:/Users/demo/HoneyPot/worktrees/page-des-intervenants".into(),
        }],
        diff: diff(),
        ..view
    }
}
