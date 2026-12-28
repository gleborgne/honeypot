//! The name of a task, from what the human wrote about it.

use honeypot_client::{board::BoardTask, description::without_images};
use honeypot_core::{ProjectId, TaskId};

const TITLE_CHARS: usize = 80;

/// A point-based title when another task sharing a project has the current title.
pub fn suggested_title(
    task: &TaskId,
    title: &str,
    projects: &[ProjectId],
    first_point: &str,
    tasks: &[BoardTask],
) -> Option<String> {
    let normalize = |text: &str| text.trim().to_lowercase();
    let title = normalize(title);
    let suggested = title_of(first_point);
    let alternative = normalize(&suggested);
    if title.is_empty() || alternative.is_empty() || alternative == title {
        return None;
    }
    let mut duplicates = false;
    for other in tasks
        .iter()
        .filter(|other| other.id != *task && other.projects.iter().any(|id| projects.contains(id)))
    {
        let other_title = normalize(&other.title);
        if other_title == alternative {
            return None;
        }
        duplicates |= other_title == title;
    }
    duplicates.then_some(suggested)
}

/// The first line with words, without its Markdown marks, cut at a word.
pub fn title_of(text: &str) -> String {
    let text = without_images(text).replace("**", "");
    let line = text
        .lines()
        .map(|l| {
            let l = l.trim().trim_start_matches(['#', '-', '*', '>', ' ']);
            l.strip_prefix("[ ] ").unwrap_or(l).trim()
        })
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    if line.chars().count() <= TITLE_CHARS {
        return line.to_owned();
    }
    let cut: String = line.chars().take(TITLE_CHARS).collect();
    let cut = match cut.rsplit_once(' ') {
        Some((words, _)) if words.chars().count() > TITLE_CHARS / 2 => words.to_owned(),
        _ => cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', ' ', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::{BoardClient, mock::MockClient};

    #[test]
    fn a_duplicate_in_the_same_project_gets_the_first_points_title() {
        let client = MockClient::new();
        let task = client.board_task(&TaskId::from("t-azure")).unwrap();
        let project = ProjectId::from("honeypot");
        let mut other = task.clone();
        other.id = TaskId::from("other");
        other.title = "  AMÉLIORATIONS UX ".into();
        other.projects = vec![project.clone()];
        let suggested = |tasks: &[BoardTask], point: &str| {
            suggested_title(
                &task.id,
                "améliorations ux",
                std::slice::from_ref(&project),
                point,
                tasks,
            )
        };
        assert_eq!(
            suggested(&[other.clone()], "- **Fix the phone menu**\nMore detail"),
            Some("Fix the phone menu".into())
        );
        assert_eq!(suggested(&[other.clone()], "améliorations UX"), None);
        assert_eq!(suggested(&[other.clone()], "![a](attachments/a.png)"), None);
        other.projects = vec![ProjectId::from("elsewhere")];
        assert_eq!(suggested(&[other], "Fix the phone menu"), None);
    }

    #[test]
    fn a_title_is_the_first_line_with_words() {
        assert_eq!(title_of("\n# **Fix** the images\nmore"), "Fix the images");
        assert_eq!(title_of("- [ ] Try it"), "Try it");
        assert_eq!(title_of("![a](attachments/a.png)\n"), "");
        assert_eq!(
            title_of("\n  # Trier les sessions\nsuite"),
            "Trier les sessions"
        );
        assert_eq!(title_of("- une puce"), "une puce");
        assert_eq!(title_of("- [ ] **trier** les dates"), "trier les dates");
        assert_eq!(
            title_of("![capture 1](attachments/capture-1.png)\nTrier"),
            "Trier"
        );
        assert_eq!(title_of("   \n"), "");
        let sentence = "Dans le programme, les sessions ne sont pas triées par heure de début quand \
                    on change de jour";
        assert_eq!(
            title_of(sentence),
            "Dans le programme, les sessions ne sont pas triées par heure de début quand on…"
        );
        assert!(title_of(&"é".repeat(200)).chars().count() <= TITLE_CHARS + 1);
        let long = title_of(&"word ".repeat(40));
        assert!(long.ends_with("word…") && long.chars().count() <= TITLE_CHARS + 1);
    }
}
