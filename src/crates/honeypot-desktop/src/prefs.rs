//! Small per-machine choices of the window, kept between runs: the folded digest, the last recipe
//! launched, the view of the agents. A JSON file in the data folder (live state never goes in the root folder, spec §14).
//!
//! Never an error for the user: when the file cannot be read or written the choice only lasts
//! until the app closes. In `--mock` mode nothing is written ([`keep_in_memory`]).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use honeypot_dictation::Choice;
use honeypot_view::appearance::Appearance;
use honeypot_view::board::Group;
use honeypot_view::dependents::Sort;
use honeypot_view::machines::Profile;
use honeypot_view::thread::{ReadingWidth, Side};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    point_pin: Option<String>,
    shortcuts: BTreeMap<String, String>,
    /// The look of the app.
    appearance: Appearance,
    /// The `published_at` (RFC 3339) of the digest the user folded: a newer digest opens again.
    folded_digest: Option<String>,
    /// The same for the one the user opened, whatever room it takes.
    opened_digest: Option<String>,
    /// The orchestration launched last: the first choice of the next launch.
    last_recipe: Option<String>,
    /// The Agents column shows its inbox view, not the tree.
    agents_inbox: bool,
    /// The list of the tasks is folded into its rail; `None`: by the width of the window.
    tasks_folded: Option<bool>,
    /// The same for the column of the open task.
    column_folded: Option<bool>,
    /// The open section of that column (agents, git, files); `None`: they are all closed.
    drawer: Option<usize>,
    /// How wide the list of the tasks and that column are; `None`: the usual width.
    tasks_width: Option<f32>,
    column_width: Option<f32>,
    /// The same for the list of the files of a review.
    review_files_width: Option<f32>,
    /// How wide the conversations are.
    reading_width: ReadingWidth,
    /// The last place read in the conversation of each agent, the latest read at the end.
    last_seen: Vec<(String, u64)>,
    /// The folded groups of tasks, on the Board and in the list, in the order of `Group::ALL`.
    /// A group without a place here (a newer one) is as in [`folded_at_first`].
    groups_folded: Vec<bool>,
    /// The lines of the Projects view the human folded or unfolded, by `Node::key`.
    tree_open: BTreeMap<String, bool>,
    /// The order of the tasks that wait for the human.
    your_turn_sort: Sort,
    /// The other machines, without their keys (`machines/keys.rs`).
    machines: Vec<Profile>,
    /// The speech model and the microphone.
    dictation: Choice,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            point_pin: None,
            shortcuts: BTreeMap::new(),
            appearance: Appearance::default(),
            folded_digest: None,
            opened_digest: None,
            last_recipe: None,
            agents_inbox: false,
            tasks_folded: None,
            column_folded: None,
            drawer: Some(0),
            tasks_width: None,
            column_width: None,
            review_files_width: None,
            reading_width: ReadingWidth::default(),
            last_seen: Vec::new(),
            groups_folded: Vec::new(),
            tree_open: BTreeMap::new(),
            your_turn_sort: Sort::default(),
            machines: Vec::new(),
            dictation: Choice::default(),
        }
    }
}

struct State {
    prefs: Prefs,
    /// `None`: nothing is written (mock mode).
    path: Option<PathBuf>,
    loaded: bool,
}

fn state() -> MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            Mutex::new(State {
                prefs: Prefs::default(),
                path: crate::service_process::data_layout()
                    .map(|layout| layout.root().join("desktop-prefs.json")),
                loaded: false,
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn load(st: &mut State) {
    if st.loaded {
        return;
    }
    st.loaded = true;
    st.prefs = st
        .path
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
}

/// Mock mode: choices last for the run only, the user's data folder is left alone.
pub fn keep_in_memory() {
    let mut st = state();
    st.path = None;
    st.loaded = true;
}

/// Did the user fold (`true`) or open (`false`) the digest published at `published_at` (RFC
/// 3339)? `None`: neither, the room of the page decides.
pub fn digest_choice(published_at: &str) -> Option<bool> {
    let mut st = state();
    load(&mut st);
    if st.prefs.folded_digest.as_deref() == Some(published_at) {
        Some(true)
    } else if st.prefs.opened_digest.as_deref() == Some(published_at) {
        Some(false)
    } else {
        None
    }
}

/// Folds (or opens again) the digest published at `published_at`.
pub fn set_digest_folded(published_at: &str, folded: bool) {
    let mut st = state();
    load(&mut st);
    let (now, before) = (published_at.to_owned(), None);
    (st.prefs.folded_digest, st.prefs.opened_digest) = if folded {
        (Some(now), before)
    } else {
        (before, Some(now))
    };
    save(&st);
}

fn save(st: &State) {
    if let (Some(path), Ok(text)) = (&st.path, serde_json::to_string(&st.prefs)) {
        let _ = std::fs::write(path, text);
    }
}

pub fn appearance() -> Appearance {
    let mut st = state();
    load(&mut st);
    st.prefs.appearance.clone()
}

pub fn set_appearance(choice: Appearance) {
    let mut st = state();
    load(&mut st);
    st.prefs.appearance = choice;
    save(&st);
}

pub fn point_pin() -> Option<String> {
    let mut st = state();
    load(&mut st);
    st.prefs.point_pin.clone()
}
pub fn pin_point(task: Option<String>) {
    let mut st = state();
    load(&mut st);
    st.prefs.point_pin = task;
    save(&st);
}
pub fn shortcuts() -> BTreeMap<String, String> {
    let mut st = state();
    load(&mut st);
    st.prefs.shortcuts.clone()
}
pub fn set_shortcuts(map: BTreeMap<String, String>) {
    let mut st = state();
    load(&mut st);
    st.prefs.shortcuts = map;
    save(&st);
}

pub fn dictation() -> Choice {
    let mut st = state();
    load(&mut st);
    st.prefs.dictation.clone()
}

pub fn set_dictation(choice: Choice) {
    let mut st = state();
    load(&mut st);
    st.prefs.dictation = choice;
    save(&st);
}

pub fn machines() -> Vec<Profile> {
    let mut st = state();
    load(&mut st);
    st.prefs.machines.clone()
}

pub fn set_machines(machines: Vec<Profile>) {
    let mut st = state();
    load(&mut st);
    st.prefs.machines = machines;
    save(&st);
}

pub fn last_recipe() -> Option<String> {
    let mut st = state();
    load(&mut st);
    st.prefs.last_recipe.clone()
}

pub fn set_last_recipe(name: &str) {
    let mut st = state();
    load(&mut st);
    st.prefs.last_recipe = Some(name.to_owned());
    save(&st);
}

pub fn agents_inbox() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.agents_inbox
}

pub fn set_agents_inbox(inbox: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.agents_inbox = inbox;
    save(&st);
}

pub fn tasks_folded() -> Option<bool> {
    let mut st = state();
    load(&mut st);
    st.prefs.tasks_folded
}

pub fn set_tasks_folded(folded: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.tasks_folded = Some(folded);
    save(&st);
}

pub fn column_folded() -> Option<bool> {
    let mut st = state();
    load(&mut st);
    st.prefs.column_folded
}

pub fn set_column_folded(folded: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.column_folded = Some(folded);
    save(&st);
}

/// Is this section of the column of a task open?
pub fn drawer_open(ix: usize) -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.drawer == Some(ix)
}

/// Opening a section closes the others.
pub fn set_drawer_open(ix: usize, open: bool) {
    let mut st = state();
    load(&mut st);
    if open {
        st.prefs.drawer = Some(ix);
    } else if st.prefs.drawer == Some(ix) {
        st.prefs.drawer = None;
    }
    save(&st);
}

/// How wide the human wants this column.
pub fn side_width(side: Side) -> f32 {
    let mut st = state();
    load(&mut st);
    let width = match side {
        Side::Tasks => st.prefs.tasks_width,
        Side::Task => st.prefs.column_width,
        Side::ReviewFiles => st.prefs.review_files_width,
    };
    Side::allowed(width.unwrap_or(side.usual()))
}

/// Not written yet: it changes with each move of the mouse. See [`keep_side_widths`].
pub fn set_side_width(side: Side, width: f32) {
    let mut st = state();
    load(&mut st);
    let width = Some(Side::allowed(width));
    match side {
        Side::Tasks => st.prefs.tasks_width = width,
        Side::Task => st.prefs.column_width = width,
        Side::ReviewFiles => st.prefs.review_files_width = width,
    }
}

/// Writes the widths, once the mouse let the edge go.
pub fn keep_side_widths() {
    save(&state());
}

pub fn reading_width() -> ReadingWidth {
    let mut st = state();
    load(&mut st);
    st.prefs.reading_width
}

pub fn set_reading_width(width: ReadingWidth) {
    let mut st = state();
    load(&mut st);
    st.prefs.reading_width = width;
    save(&st);
}

pub fn your_turn_sort() -> Sort {
    let mut st = state();
    load(&mut st);
    st.prefs.your_turn_sort
}

pub fn set_your_turn_sort(sort: Sort) {
    let mut st = state();
    load(&mut st);
    st.prefs.your_turn_sort = sort;
    save(&st);
}

/// Agents whose last place read is kept.
const SEEN_AGENTS: usize = 300;

/// The last place the human read in this conversation; `None`: never opened.
pub fn last_seen(agent: &str) -> Option<u64> {
    let mut st = state();
    load(&mut st);
    let seen = &st.prefs.last_seen;
    seen.iter()
        .find(|(name, _)| name == agent)
        .map(|(_, at)| *at)
}

pub fn set_last_seen(agent: &str, at: u64) {
    let mut st = state();
    load(&mut st);
    let seen = &mut st.prefs.last_seen;
    seen.retain(|(name, _)| name != agent);
    seen.push((agent.to_owned(), at));
    let extra = seen.len().saturating_sub(SEEN_AGENTS);
    seen.drain(..extra);
    save(&st);
}

fn folded_at_first(group: Group) -> bool {
    matches!(group, Group::Later | Group::DoneEarlier | Group::Closed)
}

fn group_place(group: Group) -> usize {
    Group::ALL.iter().position(|g| *g == group).unwrap_or(0)
}

/// Is this group of tasks open? The Board and the list of the tasks share the answer.
pub fn group_open(group: Group) -> bool {
    let mut st = state();
    load(&mut st);
    let folded = st.prefs.groups_folded.get(group_place(group));
    !folded.copied().unwrap_or(folded_at_first(group))
}

pub fn set_group_open(group: Group, open: bool) {
    let mut st = state();
    load(&mut st);
    let folds = &mut st.prefs.groups_folded;
    let known = folds.len().min(Group::ALL.len());
    folds.extend(Group::ALL[known..].iter().map(|g| folded_at_first(*g)));
    folds[group_place(group)] = !open;
    save(&st);
}

/// The lines of the Projects view that were folded or unfolded by hand.
pub fn tree_open() -> BTreeMap<String, bool> {
    let mut st = state();
    load(&mut st);
    st.prefs.tree_open.clone()
}

pub fn set_tree_open(lines: impl IntoIterator<Item = (String, bool)>) {
    let mut st = state();
    load(&mut st);
    st.prefs.tree_open.extend(lines);
    save(&st);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_place_read_is_kept_for_the_latest_agents() {
        keep_in_memory();
        assert_eq!(last_seen("run/old"), None);
        set_last_seen("run/old", 4);
        set_last_seen("run/old", 7);
        assert_eq!(last_seen("run/old"), Some(7));
        for n in 0..SEEN_AGENTS {
            set_last_seen(&format!("run/{n}"), 1);
        }
        assert_eq!(last_seen("run/old"), None);
        assert_eq!(last_seen("run/0"), Some(1));
    }

    #[test]
    fn choices_written_before_a_group_existed_are_kept() {
        let old = r#"{"last_recipe":"dev","groups_folded":[false,false,false,true,false,false]}"#;
        let prefs: Prefs = serde_json::from_str(old).unwrap();
        assert_eq!(prefs.last_recipe.as_deref(), Some("dev"));
        keep_in_memory();
        state().prefs.groups_folded = prefs.groups_folded;
        assert!(group_open(Group::DoneEarlier));
        assert!(!group_open(Group::Closed));
        set_group_open(Group::Closed, true);
        assert!(group_open(Group::Closed) && group_open(Group::DoneEarlier));
        assert!(!group_open(Group::Later));
    }

    #[test]
    fn opening_a_section_closes_the_others() {
        keep_in_memory();
        let open = || [0, 1, 2].map(drawer_open);
        set_drawer_open(1, true);
        assert_eq!(open(), [false, true, false]);
        set_drawer_open(2, true);
        assert_eq!(open(), [false, false, true]);
        set_drawer_open(1, false);
        assert_eq!(open(), [false, false, true]);
        set_drawer_open(2, false);
        assert_eq!(open(), [false, false, false]);
    }

    #[test]
    fn the_choice_made_for_a_digest_lasts_until_a_newer_one_comes() {
        keep_in_memory();
        assert_eq!(digest_choice("2026-12-03T08:00:00Z"), None);
        set_digest_folded("2026-12-03T08:00:00Z", true);
        assert_eq!(digest_choice("2026-12-03T08:00:00Z"), Some(true));
        set_digest_folded("2026-12-03T08:00:00Z", false);
        assert_eq!(digest_choice("2026-12-03T08:00:00Z"), Some(false));
        // Nothing was chosen for a newer digest.
        assert_eq!(digest_choice("2026-12-04T08:00:00Z"), None);
    }
}
