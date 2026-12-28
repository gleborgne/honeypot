//! A point as an agent reads it: what is asked, where, and what the human said of the answer
//! before.

use super::{TASK_POINTS, TaskPoint};
use crate::{NoteSide, PointPlace};

/// How a list of points begins in what an agent reads.
const INTRO: &str = "Points the user entrusts to you (items of `task-points`):";
/// The same, in the journals written before.
const INTRO_BEFORE: &str = "Points the human entrusts to you (items of `task-points`):";
/// What comes before the number the human knows, in the list of the points.
const CALLED: &str = " (the user calls it point ";
const CALLED_BEFORE: &str = " (the human calls it point ";
/// Several points are written one by one, as they come to mind: the work may be cut otherwise.
const TOGETHER: &str = "Read them all before you start. They were written one by one: some may \
overlap, depend on each other or touch the same files. Cut the work again in the way that is \
the most efficient (group, split, reorder), rather than doing them blindly in this order. Then \
answer each point for itself: its own status and its own proof. When two points contradict each \
other, say so and ask.";
/// Longest line kept of the answer before, in characters.
const ANSWER_CHARS: usize = 200;

impl TaskPoint {
    pub fn for_agent(&self) -> String {
        let mut text = self.text.trim().to_owned();
        if let Some(place) = &self.place {
            text.push_str(&format!("\n\n{}", about(place)));
        }
        let mut judged = self.rounds.iter().rev();
        let again = judged.find_map(|round| Some((round, round.opinion.as_ref()?)));
        let Some((round, opinion)) = again.filter(|(_, opinion)| !opinion.good) else {
            return text;
        };
        match opinion.note.as_deref().map(str::trim) {
            Some(note) if !note.is_empty() => {
                text.push_str(&format!("\n\nThe user asks for it again:\n\n{note}"));
            }
            _ => text.push_str("\n\nThe user asks for it again."),
        }
        let answer = round.answer.as_ref().and_then(|a| a.text.as_deref());
        if let Some(line) = answer.and_then(first_line) {
            text.push_str(&format!("\n\nThe answer before was: {line}"));
        }
        text
    }

    /// Its heading in a request, then all of it. The heading is how HoneyPot finds it again.
    pub fn block(&self) -> String {
        format!("{}\n\n{}", heading(self.id), self.for_agent())
    }
}

/// The points entrusted to an agent: a short list, then each of them in full.
pub fn points_for_agent(points: &[&TaskPoint]) -> String {
    let mut text = format!("{INTRO}\n");
    for point in points {
        text.push_str(&format!(
            "\n- `{TASK_POINTS}#{}`{CALLED}{}): {}",
            point.id, point.number, point.item.title
        ));
    }
    if points.len() > 1 {
        text.push_str(&format!("\n\n{TOGETHER}"));
    }
    for point in points {
        text.push_str(&format!("\n\n{}", point.block()));
    }
    text
}

/// Whether a text an agent was given holds this point.
pub fn holds_point(text: &str, id: u64) -> bool {
    let heading = heading(id);
    text.lines().any(|line| line.trim_end() == heading)
}

/// What was written before the points, when a text gives some to an agent.
pub fn before_points(text: &str) -> Option<&str> {
    split_at_points(text).map(|(words, _)| words.trim())
}

/// The points a text gives to an agent, by the numbers and the titles the human knows.
pub fn points_given(text: &str) -> Option<Vec<(u32, &str)>> {
    let (_, given) = split_at_points(text)?;
    let list = given.lines().skip_while(|line| line.trim().is_empty());
    let list = list.map_while(|line| {
        let line = line.strip_prefix("- `")?;
        let called = line.split_once(CALLED);
        let (_, rest) = called.or_else(|| line.split_once(CALLED_BEFORE))?;
        let (number, title) = rest.split_once("):")?;
        Some((number.parse().ok()?, title.trim()))
    });
    Some(list.collect())
}

fn split_at_points(text: &str) -> Option<(&str, &str)> {
    text.split_once(INTRO)
        .or_else(|| text.split_once(INTRO_BEFORE))
}

fn heading(id: u64) -> String {
    format!("### #{id}")
}

fn about(place: &PointPlace) -> String {
    let what = match place {
        PointPlace::Code {
            repo,
            path,
            revision,
            side,
            lines,
            ..
        } => {
            let lines = match lines.start == lines.end {
                true => format!("line {}", lines.start),
                false => format!("lines {} to {}", lines.start, lines.end),
            };
            let repo = repo.as_ref().map(|r| format!(" of `{r}`"));
            let old = match side {
                NoteSide::Old => " before the changes",
                NoteSide::New | NoteSide::Reviewed => "",
            };
            let revision = revision.as_ref().map(|r| format!(" (at `{r}`)"));
            format!(
                "`{path}`{}, {lines}{old}{}",
                repo.unwrap_or_default(),
                revision.unwrap_or_default()
            )
        }
        PointPlace::Message { .. } => "this message of the conversation".to_owned(),
        PointPlace::Document {
            name,
            version,
            section,
            ..
        } => {
            let section = section.as_ref().map(|s| format!(", section “{s}”"));
            format!(
                "the document `{name}`, version {version}{}",
                section.unwrap_or_default()
            )
        }
        PointPlace::Terminal { .. } => "this text of the terminal".to_owned(),
    };
    let quoted: Vec<String> = place
        .excerpt()
        .trim_end()
        .lines()
        .map(|line| format!("> {line}"))
        .collect();
    match quoted.is_empty() {
        true => format!("About {what}."),
        false => format!("About {what}:\n\n{}", quoted.join("\n")),
    }
}

fn first_line(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(match line.char_indices().nth(ANSWER_CHARS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, AgentRef, ItemStatus, PlaceLines};

    #[test]
    fn a_point_asked_again_says_the_note_and_the_answer_before() {
        let at = "2026-12-01T08:00:00Z".parse().unwrap();
        let mut point = TaskPoint::new(30, at, "The menu is slow\n", false);
        point.number = 4;
        point.place = Some(PointPlace::Code {
            repo: None,
            path: "src/menu.rs".into(),
            revision: None,
            side: NoteSide::New,
            lines: PlaceLines { start: 52, end: 52 },
            excerpt: "load();".into(),
        });
        let asked = "The menu is slow\n\nAbout `src/menu.rs`, line 52:\n\n> load();";
        assert_eq!(point.for_agent(), asked);

        let dev = Actor::Agent(AgentRef {
            execution: "run".into(),
            agent: "dev-1".into(),
        });
        let answer = "Loaded later.\n![proof](a.png)".to_owned();
        point.update(at, &dev, ItemStatus::Done, Some(&answer), None);
        assert_eq!(point.for_agent(), asked);
        point.judge(at, false, Some("Still slow on a phone.".into()), None);
        let again = format!(
            "{asked}\n\nThe user asks for it again:\n\nStill slow on a phone.\n\nThe answer \
             before was: Loaded later."
        );
        assert_eq!(point.for_agent(), again);
        let text = points_for_agent(&[&point]);
        assert_eq!(
            text,
            format!(
                "Points the user entrusts to you (items of `task-points`):\n\n- \
                 `task-points#30` (the user calls it point 4): The menu is slow\n\n### \
                 #30\n\n{again}"
            )
        );
        assert!(holds_point(&text, 30) && !holds_point(&text, 3));
        assert_eq!(before_points(&format!("Hello\n\n{text}")), Some("Hello"));
        assert_eq!(before_points("Hello"), None);
        assert_eq!(points_given(&text), Some(vec![(4, "The menu is slow")]));
        assert_eq!(points_given("Hello"), None);

        // One point has nothing to be grouped with; several are read before the work is cut.
        assert!(!text.contains(TOGETHER));
        let both = points_for_agent(&[&point, &point]);
        assert!(both.contains(TOGETHER), "{both}");
        let line = (4, "The menu is slow");
        assert_eq!(points_given(&both), Some(vec![line, line]));
    }

    #[test]
    fn the_points_of_an_older_journal_are_still_found() {
        let text = "Hello\n\nPoints the human entrusts to you (items of `task-points`):\n\n\
                    - `task-points#30` (the human calls it point 4): The menu is slow\n\n### #30";
        assert_eq!(before_points(text), Some("Hello"));
        assert_eq!(points_given(text), Some(vec![(4, "The menu is slow")]));
    }
}
