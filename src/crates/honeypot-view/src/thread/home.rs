//! The first page of a task: how many columns it has, and what is said in short on it.

use honeypot_client::{ChangedFile, TaskPlace};

/// Under this, everything is in one column.
const TWO_FROM: f32 = 1080.;
/// From here, the request has a column of its own.
const THREE_FROM: f32 = 1700.;

/// The columns of the page, with the widths of the ones around the conversation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HomeLayout {
    /// The conversation, with the request folded on top of it.
    One,
    /// The conversation, then "where it stands" with the request under it.
    Two { side: f32 },
    /// The request, the conversation, "where it stands".
    Three { request: f32, status: f32 },
}

/// The columns that fit in a page of this width, in logical pixels.
pub fn home_layout(width: f32) -> HomeLayout {
    if width < TWO_FROM {
        HomeLayout::One
    } else if width < THREE_FROM {
        HomeLayout::Two {
            side: (width * 0.34).clamp(360., 520.),
        }
    } else {
        HomeLayout::Three {
            request: (width * 0.28).clamp(460., 816.),
            status: (width * 0.22).clamp(370., 600.),
        }
    }
}

/// The first words of a Markdown text, on one line: no title marks, no bullets, no images.
pub fn excerpt(text: &str) -> String {
    text.lines()
        .map(|line| {
            line.trim()
                .trim_start_matches(['#', '>', '-', '*'])
                .trim_start()
        })
        .filter(|line| !line.is_empty() && !line.starts_with("!["))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(400)
        .collect()
}

/// The files changed and not committed yet, each with the place it is in.
pub fn changed_files(places: &[TaskPlace]) -> Vec<(&TaskPlace, &ChangedFile)> {
    places
        .iter()
        .filter_map(|place| Some((place, place.git.as_ref()?)))
        .flat_map(|(place, git)| git.files.iter().map(move |file| (place, file)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::PlacesClient;
    use honeypot_client::mock::MockClient;
    use honeypot_client::mock::board::BIG_TASK;
    use honeypot_core::TaskId;

    #[test]
    fn the_columns_follow_the_width() {
        assert_eq!(home_layout(620.), HomeLayout::One);
        assert_eq!(home_layout(1079.), HomeLayout::One);
        assert!(matches!(home_layout(1080.), HomeLayout::Two { .. }));
        assert!(matches!(home_layout(1699.), HomeLayout::Two { .. }));
        assert!(matches!(home_layout(1700.), HomeLayout::Three { .. }));
    }

    #[test]
    fn the_conversation_stays_the_widest_column() {
        for width in (1080..5200).step_by(20) {
            let width = width as f32;
            let (left, right) = match home_layout(width) {
                HomeLayout::One => unreachable!(),
                HomeLayout::Two { side } => (0., side),
                HomeLayout::Three { request, status } => (request, status),
            };
            let talk = width - left - right;
            assert!(talk > left.max(right) && talk > 640., "{width}: {talk}");
        }
    }

    #[test]
    fn an_excerpt_keeps_the_words_only() {
        let text = "# Title\n\n![capture 1](attachments/capture-1.png)\n- one\n- two\n";
        assert_eq!(excerpt(text), "Title one two");
        assert_eq!(excerpt("  \n"), "");
    }

    #[test]
    fn the_changed_files_of_every_place_are_listed() {
        let places = MockClient::new().places(&TaskId::from(BIG_TASK)).unwrap();
        let count: usize = places
            .iter()
            .filter_map(|p| p.git.as_ref())
            .map(|git| git.files.len())
            .sum();
        let files = changed_files(&places);
        assert!(count > 0);
        assert_eq!(files.len(), count);
        assert!(
            files
                .iter()
                .all(|(p, f)| p.git.as_ref().unwrap().files.contains(f))
        );
    }
}
