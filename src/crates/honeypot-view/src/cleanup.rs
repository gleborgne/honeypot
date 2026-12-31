//! The panel "Task disk usage": how big the finished and closed tasks are, and which ones the
//! human ticks to delete them.

use honeypot_core::TaskId;
use honeypot_i18n::{tr, trf, trn};

use crate::board::Group;
use crate::project_sheet::size_words;

/// The groups it lists, in order.
pub const GROUPS: [Group; 2] = [Group::Closed, Group::Finished];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: TaskId,
    pub group: Group,
    pub title: String,
    /// `None`: not measured yet. `Err`: its size cannot be read.
    pub bytes: Option<Result<u64, ()>>,
    pub ticked: bool,
}

impl Entry {
    pub fn new(id: TaskId, group: Group, title: String) -> Self {
        Self {
            id,
            group,
            title,
            bytes: None,
            ticked: false,
        }
    }

    pub fn size(&self) -> String {
        match self.bytes {
            None => tr("ui.group_actions.measure"),
            Some(Ok(bytes)) => size_words(bytes),
            Some(Err(())) => tr("ui.group_actions.missing"),
        }
    }
}

/// How many tasks of a group are ticked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ticked {
    None,
    Some,
    All,
}

/// Nothing is ticked at first: a deletion is always asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Usage {
    pub entries: Vec<Entry>,
}

impl Usage {
    pub fn measuring(&self) -> bool {
        self.entries.iter().any(|e| e.bytes.is_none())
    }

    pub fn of(&self, group: Group) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.group == group)
    }

    pub fn ticked(&self, group: Group) -> Ticked {
        let all = self.of(group).count();
        match self.of(group).filter(|e| e.ticked).count() {
            0 => Ticked::None,
            n if n == all => Ticked::All,
            _ => Ticked::Some,
        }
    }

    pub fn toggle(&mut self, id: &TaskId) {
        if let Some(entry) = self.entries.iter_mut().find(|e| e.id == *id) {
            entry.ticked = !entry.ticked;
        }
    }

    /// Ticks the whole group, or clears it when it is all ticked already.
    pub fn toggle_group(&mut self, group: Group) {
        let on = self.ticked(group) != Ticked::All;
        for entry in self.entries.iter_mut().filter(|e| e.group == group) {
            entry.ticked = on;
        }
    }

    pub fn chosen(&self) -> Vec<TaskId> {
        let ticked = self.entries.iter().filter(|e| e.ticked);
        ticked.map(|e| e.id.clone()).collect()
    }

    /// The size of a whole group.
    pub fn total(&self, group: Group) -> String {
        sum(self.of(group))
    }

    /// "3 tasks ticked · 215 MB", or what to do when none is.
    pub fn chosen_words(&self) -> String {
        match self.chosen().len() {
            0 => tr("ui.group_actions.tick"),
            n => {
                let size = sum(self.entries.iter().filter(|e| e.ticked));
                format!("{} · {size}", trn("ui.group_actions.ticked", n))
            }
        }
    }
}

fn sum<'a>(entries: impl Iterator<Item = &'a Entry>) -> String {
    let sizes: Vec<_> = entries.map(|e| e.bytes).collect();
    let measured: Vec<u64> = sizes.iter().filter_map(|b| b.as_ref()?.ok()).collect();
    let size = || size_words(measured.iter().sum());
    if sizes.iter().any(Option::is_none) {
        tr("ui.group_actions.measure")
    } else if measured.is_empty() {
        tr("ui.group_actions.missing")
    } else if measured.len() == sizes.len() {
        size()
    } else {
        let missing = sizes.len() - measured.len();
        let args = [("n", missing.to_string()), ("size", size())];
        trf("ui.group_actions.partial", &args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::tests::sample::both;

    fn usage() -> Usage {
        let entry = |id: &str, group, bytes| Entry {
            bytes,
            ..Entry::new(id.into(), group, id.to_owned())
        };
        Usage {
            entries: vec![
                entry("a", Group::Closed, Some(Ok(53_000_000))),
                entry("b", Group::Finished, Some(Ok(24_000_000))),
                entry("c", Group::Finished, Some(Ok(36_000_000))),
            ],
        }
    }

    #[test]
    fn nothing_is_chosen_until_the_human_ticks() {
        let mut usage = usage();
        assert!(usage.chosen().is_empty());
        usage.toggle(&"b".into());
        assert_eq!(usage.chosen(), ["b".into()]);
        assert_eq!(usage.ticked(Group::Finished), Ticked::Some);
        assert_eq!(usage.ticked(Group::Closed), Ticked::None);
        usage.toggle(&"b".into());
        assert!(usage.chosen().is_empty());
    }

    #[test]
    fn a_group_is_ticked_whole_then_cleared() {
        let mut usage = usage();
        usage.toggle(&"b".into());
        usage.toggle(&"a".into());
        // Half ticked: a click completes it.
        usage.toggle_group(Group::Finished);
        assert_eq!(usage.ticked(Group::Finished), Ticked::All);
        assert_eq!(usage.chosen().len(), 3);
        usage.toggle_group(Group::Finished);
        assert_eq!(usage.chosen(), ["a".into()]);
        assert_eq!(Usage::default().ticked(Group::Closed), Ticked::None);
    }

    #[test]
    fn the_foot_says_how_much_goes() {
        let mut usage = usage();
        usage.toggle_group(Group::Finished);
        let [fr, en] = both(|| usage.chosen_words());
        assert_eq!(fr, "2 tâches cochées · 60 Mo");
        assert_eq!(en, "2 tasks ticked · 60 MB");
        // One size is not known yet, then cannot be read.
        usage.entries[1].bytes = None;
        let [fr, _] = both(|| usage.chosen_words());
        assert!(fr.ends_with("Calcul…"), "{fr}");
        usage.entries[1].bytes = Some(Err(()));
        let [fr, _] = both(|| usage.chosen_words());
        assert!(
            fr.contains("36 Mo") && fr.contains("1 indisponible"),
            "{fr}"
        );
    }
}
