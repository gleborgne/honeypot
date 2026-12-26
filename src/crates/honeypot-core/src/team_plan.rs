//! The parts of a plan that can go forward at the same time: groups of items that wait for each
//! other or aim at the same files. A help, not a guarantee: a plan says what its author foresaw.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{DocumentRecord, ItemRecord};

mod globs;
#[cfg(test)]
mod tests;

use globs::{Budget, Pattern};

/// Longest title of a part, in characters.
const MAX_TITLE: usize = 80;
/// Most comparisons made to cut a plan: some tens of milliseconds. A plan of sixty items that
/// name twenty files each takes a small part of it.
const MAX_STEPS: usize = 20_000_000;

/// Items one agent does, in the order of the plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPart {
    /// The id of its first item: stable while the plan stays the same.
    pub id: String,
    pub title: String,
    pub items: Vec<PartItem>,
    /// Every file its items plan to change, once each, as the plan writes them.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartItem {
    pub id: String,
    /// Its place in the plan, starting at 1.
    pub number: u32,
    pub title: String,
}

/// The parts of `items` that remain. What is handled links nothing any more: nobody waits for it
/// and nobody writes for it. An id nobody knows is ignored, and items that wait for each other in
/// a circle are one part. `None` for a plan too large to be cut: nobody can tell its parts.
fn parts(items: &[ItemRecord]) -> Option<Vec<TeamPart>> {
    let open: Vec<(u32, &ItemRecord)> = (1u32..)
        .zip(items)
        .filter(|(_, item)| !item.status.is_handled())
        .collect();
    let budget = Budget::new(MAX_STEPS);
    let files: Vec<Vec<Pattern>> = open
        .iter()
        .map(|(_, item)| item.files.iter().filter_map(|f| Pattern::new(f)).collect())
        .collect();
    let mut groups = Groups::new(open.len());
    for (a, (_, item)) in open.iter().enumerate() {
        for id in &item.waits_for {
            budget.spend(open.len())?;
            if let Some(b) = open.iter().position(|(_, other)| other.is(id.trim())) {
                groups.join(a, b);
            }
        }
        for b in a + 1..open.len() {
            budget.spend(1)?;
            if groups.root(a) != groups.root(b) && share_a_file(&files[a], &files[b], &budget)? {
                groups.join(a, b);
            }
        }
    }
    let mut out: Vec<TeamPart> = Vec::new();
    // The place in `out` of a group, and the files it names already.
    let mut known: BTreeMap<usize, (usize, BTreeSet<&str>)> = BTreeMap::new();
    for (at, (number, item)) in open.iter().enumerate() {
        let (place, named) = known.entry(groups.root(at)).or_insert_with(|| {
            out.push(TeamPart {
                id: item.id.clone(),
                title: shortened(&item.title),
                items: Vec::new(),
                files: Vec::new(),
            });
            (out.len() - 1, BTreeSet::new())
        });
        let part = &mut out[*place];
        part.items.push(PartItem {
            id: item.id.clone(),
            number: *number,
            title: item.title.clone(),
        });
        for file in &item.files {
            if named.insert(file) {
                part.files.push(file.clone());
            }
        }
    }
    Some(out)
}

/// The parts worth a team, at most `max` of them; `None` when there is nothing to offer: fewer
/// than two, a part that names no file, whose independence nobody can tell, or a plan too large.
pub fn team_of(document: &DocumentRecord, max: usize) -> Option<Vec<TeamPart>> {
    let parts = parts(&document.items)?;
    if parts.len() < 2 || max < 2 || parts.iter().any(|p| p.files.is_empty()) {
        return None;
    }
    Some(at_most(parts, max))
}

/// Joins the smallest parts until `max` remain: one agent does them one after the other.
fn at_most(mut parts: Vec<TeamPart>, max: usize) -> Vec<TeamPart> {
    while parts.len() > max.max(1) {
        // Of two parts of the same size, the last one moves.
        let small = (0..parts.len())
            .rev()
            .min_by_key(|&i| parts[i].items.len())
            .expect("there are parts");
        let taken = parts.remove(small);
        let host = (0..parts.len())
            .rev()
            .min_by_key(|&i| parts[i].items.len())
            .expect("there are two parts at least");
        let host = &mut parts[host];
        host.items.extend(taken.items);
        host.items.sort_by_key(|i| i.number);
        let named: BTreeSet<String> = host.files.iter().cloned().collect();
        let more = taken.files.into_iter().filter(|f| !named.contains(f));
        host.files.extend(more);
        host.id = host.items[0].id.clone();
        host.title = shortened(&host.items[0].title);
    }
    parts.sort_by_key(|p| p.items[0].number);
    parts
}

fn share_a_file(a: &[Pattern], b: &[Pattern], budget: &Budget) -> Option<bool> {
    for a in a {
        for b in b {
            if a.meets(b, budget)? {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn shortened(title: &str) -> String {
    let title = title.trim();
    if title.chars().count() <= MAX_TITLE {
        return title.to_owned();
    }
    let start: String = title.chars().take(MAX_TITLE - 1).collect();
    format!("{}…", start.trim_end())
}

/// Items joined two by two.
struct Groups(Vec<usize>);

impl Groups {
    fn new(len: usize) -> Self {
        Self((0..len).collect())
    }

    fn root(&self, mut at: usize) -> usize {
        while self.0[at] != at {
            at = self.0[at];
        }
        at
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
    }
}
