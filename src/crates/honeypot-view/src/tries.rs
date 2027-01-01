//! "To try": what only the human can try, over all the tasks, grouped by where they have to be.
//!
//! What was answered since the list opened stays in its place, ticked, so that it can be undone.

use honeypot_client::tries::{OpenTry, TryAnswered};
use honeypot_core::{TaskId, TryPlace};
use honeypot_i18n::{tr, trf, trn};

const PLACES: [TryPlace; 3] = [TryPlace::Phone, TryPlace::Computer, TryPlace::Other];

/// What names a try over all the tasks.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TryKey {
    pub task: TaskId,
    pub document: String,
    pub id: String,
}

impl TryKey {
    pub fn of(open: &OpenTry) -> Self {
        Self {
            task: open.task.clone(),
            document: open.document.clone(),
            id: open.id.clone(),
        }
    }
}

/// What the human said of a try.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Fine,
    /// With the number of the point it made, once the service gave it.
    Wrong(Option<u32>),
}

impl Said {
    /// Beside the row; nothing when its tick says it all.
    pub fn words(self) -> Option<String> {
        match self {
            Self::Fine => None,
            Self::Wrong(None) => Some(tr("tries.wrong")),
            Self::Wrong(Some(number)) => {
                Some(trf("tries.wrong_point", &[("number", number.to_string())]))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryRow {
    pub of: OpenTry,
    /// `None`: still to try.
    pub said: Option<Said>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TryGroup {
    pub place: TryPlace,
    pub title: String,
    pub rows: Vec<TryRow>,
}

/// What the human answered since the list opened.
#[derive(Debug, Clone, Default)]
pub struct Answered(Vec<TryRow>);

impl Answered {
    /// `said`: `None` undoes it. The row stays in the list either way.
    pub fn say(&mut self, of: &OpenTry, said: Option<Said>) {
        let key = TryKey::of(of);
        match self.0.iter_mut().find(|row| TryKey::of(&row.of) == key) {
            Some(row) => row.said = said,
            None => self.0.push(TryRow {
                of: of.clone(),
                said,
            }),
        }
    }

    /// The service kept the answer. It says nothing of one that was undone meanwhile.
    pub fn kept(&mut self, key: &TryKey, answer: &TryAnswered) {
        let row = self.0.iter_mut().find(|row| TryKey::of(&row.of) == *key);
        if let Some(Said::Wrong(number)) = row.and_then(|row| row.said.as_mut()) {
            *number = answer.point;
        }
    }

    pub fn said(&self, key: &TryKey) -> Option<Said> {
        self.of(key)?.said
    }

    fn of(&self, key: &TryKey) -> Option<&TryRow> {
        self.0.iter().find(|row| TryKey::of(&row.of) == *key)
    }
}

/// The groups that hold something, the last asked first in each.
pub fn groups(open: &[OpenTry], answered: &Answered) -> Vec<TryGroup> {
    let fresh = open.iter().map(|of| {
        let known = answered.of(&TryKey::of(of));
        // Asked again in other words: what was said is about something else.
        let said = known
            .filter(|row| row.of.text == of.text)
            .and_then(|row| row.said);
        TryRow {
            of: of.clone(),
            said,
        }
    });
    let gone = answered.0.iter().filter(|row| {
        let key = TryKey::of(&row.of);
        !open.iter().any(|of| TryKey::of(of) == key)
    });
    let mut rows: Vec<TryRow> = fresh.chain(gone.cloned()).collect();
    rows.sort_by(|a, b| {
        let same_moment = || {
            let named = |row: &TryRow| {
                let of = &row.of;
                (of.task.clone(), of.document.clone(), of.id.clone())
            };
            named(a).cmp(&named(b))
        };
        (b.of.asked_at.cmp(&a.of.asked_at)).then_with(same_moment)
    });
    let group = |place| TryGroup {
        place,
        title: place_title(place),
        rows: rows
            .iter()
            .filter(|r| r.of.place == place)
            .cloned()
            .collect(),
    };
    let all = PLACES.into_iter().map(group);
    all.filter(|group| !group.rows.is_empty()).collect()
}

fn place_title(place: TryPlace) -> String {
    tr(match place {
        TryPlace::Phone => "tries.place.phone",
        TryPlace::Computer => "tries.place.computer",
        TryPlace::Other => "tries.place.other",
    })
}

/// The entry of the Board; `None` when there is nothing to try.
pub fn entry(open: &[OpenTry]) -> Option<String> {
    (!open.is_empty()).then(|| trn("tries.entry", open.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::TriesClient;
    use honeypot_client::mock::MockClient;

    fn sample() -> Vec<OpenTry> {
        MockClient::new().tries().unwrap()
    }

    fn places(groups: &[TryGroup]) -> Vec<(TryPlace, usize)> {
        groups.iter().map(|g| (g.place, g.rows.len())).collect()
    }

    #[test]
    fn the_phone_comes_first_and_an_empty_place_is_not_shown() {
        let open = sample();
        let all = groups(&open, &Answered::default());
        use TryPlace::{Computer, Other, Phone};
        assert_eq!(places(&all), [(Phone, 2), (Computer, 2), (Other, 1)]);
        let rows = &all[1].rows;
        assert!(rows[0].of.asked_at > rows[1].of.asked_at);
        let phone: Vec<_> = open.into_iter().filter(|t| t.place == Phone).collect();
        assert_eq!(groups(&phone, &Answered::default()).len(), 1);
        assert!(entry(&phone).unwrap().contains('2'));
        assert_eq!(entry(&[]), None);
    }

    #[test]
    fn what_was_answered_stays_in_its_place() {
        let mut open = sample();
        let before = groups(&open, &Answered::default());
        let first = open[0].clone();
        let mut answered = Answered::default();
        answered.say(&first, Some(Said::Wrong(None)));
        // The service does not list it any more.
        open.remove(0);
        answered.kept(&TryKey::of(&first), &TryAnswered { point: Some(4) });
        let after = groups(&open, &answered);
        assert_eq!(places(&after), places(&before));
        let row = |groups: &[TryGroup]| {
            let mut rows = groups.iter().flat_map(|g| g.rows.clone());
            rows.find(|row| row.of == first).unwrap()
        };
        let said = row(&after).said.unwrap();
        assert_eq!(said, Said::Wrong(Some(4)));
        assert!(said.words().unwrap().contains('4'));

        answered.say(&first, None);
        assert_eq!(row(&groups(&open, &answered)).said, None);
    }

    #[test]
    fn other_words_are_to_try_again() {
        let mut open = sample();
        let mut answered = Answered::default();
        answered.say(&open[0], Some(Said::Fine));
        open[0].text = "Something else".into();
        let all = groups(&open, &answered);
        let mut rows = all.iter().flat_map(|g| &g.rows);
        assert!(rows.all(|row| row.said.is_none()));
    }
}
