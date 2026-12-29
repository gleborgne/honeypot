//! What the reviewer is told: the request, the points an agent already got, and the changes. Never
//! a point the human kept for themselves, their review draft, nor a word of the first agent.

use honeypot_core::agent_review::ReviewScope;
use honeypot_core::document::ItemStatus;
use honeypot_core::projection::{TaskPoint, TaskRecord};

/// The most characters of the patch in the message. The reviewer opens the other files itself.
const PATCH_CHARS: usize = 60_000;

const JOB: &str = "\
You review the work that another agent did for the request above. You read; you change nothing: \
every attempt to write is refused. The code is in your working directory, as it is now. Read the \
AGENTS.md or CLAUDE.md of the repository first, when there is one: its rules apply to this work.

Check each success criterion, then look for what is wrong or missing with regard to the request, \
then for bugs. Say only what you checked in the code.

End with `submit_verdict`:
- `verdict`: `approve`, or `request_changes` when something has to change.
- `comments`: one or two sentences on the whole.
- `criteria`: for each success criterion, its number (`id`), whether it `passed`, and a `note`.
- `remarks`: at most 30, none when all is well. For each one its `severity` (`grave`: the request \
is not met, or something breaks; `medium`: to fix; `light`: a detail), a short `title`, a `text`, \
and its `place` (`path`, and `lines` of the new version) or the number of its `criterion`. When it \
is about a point of the user, its number in `point`.

Write in the language of the request.";

/// What goes after the title of the task.
/// `asked`: what the human wants the reviewer to look at.
pub fn description(
    record: &TaskRecord,
    scope: ReviewScope,
    asked: Option<&str>,
    patch: &str,
) -> String {
    let mut text = record.description.trim().to_owned();
    let points: Vec<&TaskPoint> = record.points.iter().filter(|p| is_known(p)).collect();
    if !points.is_empty() {
        text.push_str("\n\n# Points the user added\n");
        for point in points {
            text.push_str(&format!("\nPoint {}:\n{}\n", point.id, quoted(point)));
        }
    }
    text.push_str("\n\n# What you do\n\n");
    text.push_str(JOB);
    if let Some(asked) = asked {
        text.push_str(
            "\n\n# What the user asks of this review\n\n\
             It goes first when you choose what to look at. You still change nothing, and you \
             still end with `submit_verdict`.\n\n",
        );
        text.push_str(asked);
    }
    text.push_str("\n\n# The changes\n\n");
    text.push_str(match scope {
        ReviewScope::All => "All the changes of the task.\n",
        ReviewScope::LastBatch => {
            "Only the last changes of the task: judge these, not what was there before.\n"
        }
    });
    text.push_str(&changes(patch));
    text
}

/// An agent already got it. The others are still the business of the human alone.
fn is_known(point: &TaskPoint) -> bool {
    !point.rounds.is_empty() && point.item.status != ItemStatus::Dropped
}

/// The words of the human and what they were looking at, without what an agent answered.
fn quoted(point: &TaskPoint) -> String {
    let mut asked = point.clone();
    asked.rounds.clear();
    let text = asked.for_agent();
    let lines = text.lines().map(|line| format!("> {line}"));
    lines.collect::<Vec<_>>().join("\n")
}

/// One file of a patch.
struct Section<'a> {
    /// Its repository, when there are several.
    repo: Option<&'a str>,
    path: &'a str,
    text: &'a str,
}

/// The files of a patch. What Git writes of a line of code never starts a line with a letter.
fn sections(patch: &str) -> Vec<Section<'_>> {
    let mut found: Vec<Section> = Vec::new();
    let mut repo = None;
    let mut open: Option<(usize, &str)> = None;
    let mut at = 0;
    for line in patch.split_inclusive('\n') {
        let header = line.strip_prefix("diff --git ");
        let next_repo = line.strip_prefix("# repository: ");
        if (header.is_some() || next_repo.is_some())
            && let Some((start, path)) = open.take()
        {
            found.push(Section {
                repo,
                path,
                text: &patch[start..at],
            });
        }
        if let Some(name) = next_repo {
            repo = Some(name.trim_end());
        }
        if let Some(names) = header {
            open = Some((at, path_of(names.trim_end())));
        }
        at += line.len();
    }
    if let Some((start, path)) = open {
        found.push(Section {
            repo,
            path,
            text: &patch[start..],
        });
    }
    found
}

/// `a/x b/x`: a rename is a file less and a file more, so both sides have the same name.
fn path_of(names: &str) -> &str {
    let half = names.get(..names.len() / 2).unwrap_or(names);
    match half.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"').unwrap_or(quoted),
        None => half,
    }
    .trim_start_matches("a/")
}

fn changes(patch: &str) -> String {
    let files = sections(patch);
    let mut list = String::new();
    let mut shown = String::new();
    let mut left = PATCH_CHARS;
    let mut cut = 0;
    for file in &files {
        let count = file.text.chars().count();
        let fits = count <= left;
        if fits {
            left -= count;
            if let Some(repo) = file.repo {
                shown.push_str(&format!("# repository: {repo}\n"));
            }
            shown.push_str(file.text);
        } else {
            cut += 1;
        }
        let (added, removed) = lines_of(file.text);
        let repo = file.repo.map(|r| format!(" ({r})")).unwrap_or_default();
        let missing = if fits { "" } else { ", not shown below" };
        list.push_str(&format!(
            "- `{}`{repo}: +{added} −{removed}{missing}\n",
            file.path
        ));
    }
    let mut text = format!("\n{} files:\n\n{list}", files.len());
    if cut > 0 {
        text.push_str(
            "\nThe files marked \"not shown below\" are too long for this message: open them.\n",
        );
    }
    if !shown.is_empty() {
        let fence = fence(&shown);
        text.push_str(&format!("\n{fence}diff\n{}\n{fence}\n", shown.trim_end()));
    }
    text
}

/// Lines added and removed.
fn lines_of(section: &str) -> (usize, usize) {
    let code = section.lines().skip_while(|l| !l.starts_with("@@"));
    code.fold((0, 0), |(added, removed), line| {
        match line.as_bytes().first() {
            Some(b'+') => (added + 1, removed),
            Some(b'-') => (added, removed + 1),
            _ => (added, removed),
        }
    })
}

/// A fence the code cannot close.
fn fence(code: &str) -> String {
    let longest = code
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or_default();
    "`".repeat(longest.max(2) + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: &str) -> String {
        format!(
            "diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-x\n{line}\n"
        )
    }

    #[test]
    fn a_long_patch_is_cut_at_whole_files_and_the_rest_is_named() {
        let patch = format!(
            "# repository: api\n{}# repository: web\n{}{}",
            file("my file.rs", "+```"),
            file("big.lock", &format!("+{}", "y".repeat(PATCH_CHARS))),
            file("b.ts", "+diff --git is only a word here"),
        );
        let text = changes(&patch);
        assert!(text.contains("3 files"), "{text}");
        assert!(text.contains("- `my file.rs` (api): +1 −1\n"), "{text}");
        assert!(text.contains("- `big.lock` (web): +1 −1, not shown below"));
        assert!(text.contains("- `b.ts` (web): +1 −1\n"));
        assert!(!text.contains("yyyy"));
        assert!(text.contains("+diff --git is only a word here"));
        // The code holds a fence: ours is longer.
        assert!(text.contains("\n````diff\n") && text.ends_with("\n````\n"));
    }
}
