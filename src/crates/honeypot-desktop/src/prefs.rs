//! Small per-machine choices of the window, kept between runs: the last recipe launched, the view
//! of the agents, the folded groups. A JSON file in the data folder (live state never goes in the
//! root folder, spec §14).
//!
//! Never an error for the user: when the file cannot be read or written the choice only lasts
//! until the app closes. The words of a quick note are the exception: [`flush`] says it. In `--mock` mode nothing is written ([`keep_in_memory`]).

use std::collections::{BTreeMap, BTreeSet};

use honeypot_core::{AgentRef, RequestId};
use honeypot_dictation::Choice;
use honeypot_view::appearance::Appearance;
use honeypot_view::board::{Filter, Group};
use honeypot_view::dependents::Sort;
use honeypot_view::machines::Profile;
use honeypot_view::thread::{ReadingWidth, Side};
use serde::{Deserialize, Serialize};

mod writing;

pub use writing::{flush, write_nowhere};
use writing::{load, save, state};

/// The project of a new task being written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptSpot {
    /// `None`: this computer.
    #[serde(default)]
    pub machine: Option<String>,
    /// `None`: in no project.
    #[serde(default)]
    pub project: Option<String>,
}

/// What was being written in the quick note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteDraft {
    pub text: String,
    /// For a new task, not a point.
    #[serde(default)]
    pub new_task: bool,
    #[serde(default)]
    pub task: Option<String>,
    /// Written for the human alone: it must not come back as words an agent reads.
    #[serde(default)]
    pub private: bool,
    /// Where the new task goes. `None`: not known when the words were kept.
    #[serde(default)]
    pub spot: Option<KeptSpot>,
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Prefs {
    point_pin: Option<String>,
    /// The last point written was kept for oneself.
    note_private: bool,
    note_draft: Option<NoteDraft>,
    /// The keys that open the note window from any program; empty: none.
    quick_note: String,
    /// The task the last point went to, or that was chosen for one.
    point_task: Option<String>,
    /// The task whose page was opened last.
    last_task: Option<String>,
    shortcuts: BTreeMap<String, String>,
    /// The look of the app.
    appearance: Appearance,
    /// The orchestration launched last: the first choice of the next launch.
    last_recipe: Option<String>,
    /// The Agents column shows its inbox view, not the tree.
    agents_inbox: bool,
    archived_agents: BTreeSet<AgentRef>,
    /// The workers the human brought back in the list.
    kept_agents: BTreeSet<AgentRef>,
    hidden_requests: BTreeSet<RequestId>,
    /// The list of the tasks is folded into its rail; `None`: by the width of the window.
    tasks_folded: Option<bool>,
    /// The same for the column of the open task.
    column_folded: Option<bool>,
    /// The open section of that column (agents, git, files); `None`: they are all closed.
    drawer: Option<usize>,
    /// How wide the list of the tasks and that column are; `None`: the usual width.
    tasks_width: Option<f32>,
    column_width: Option<f32>,
    summary_width: Option<f32>,
    /// The same for the list of the files of a review.
    review_files_width: Option<f32>,
    /// That list is folded; `None`: by the room there is.
    review_files_folded: Option<bool>,
    /// The code of a review is in one column, even where two would fit.
    review_unified: bool,
    /// How wide the conversations are.
    reading_width: ReadingWidth,
    /// The last place read in the conversation of each agent, the latest read at the end.
    last_seen: Vec<(String, u64)>,
    /// The folded groups of tasks, on the Board and in the list, in the order of `Group::ALL`.
    /// A group without a place here (a newer one) is as in [`folded_at_first`].
    groups_folded: Vec<bool>,
    /// The finished groups were folded once, whatever the file said ([`Prefs::fold_finished_once`]).
    finished_folded: bool,
    /// The lines of the Projects view the human folded or unfolded, by `Node::key`.
    tree_open: BTreeMap<String, bool>,
    /// The order of the tasks that wait for the human.
    your_turn_sort: Sort,
    /// The other machines, without their keys (`machines/keys.rs`).
    machines: Vec<Profile>,
    /// The speech model and the microphone.
    dictation: Choice,
    /// The Board shows its list, not its cards.
    board_list: bool,
    /// The filter of that list.
    list_filter: Option<Filter>,
    /// The language of the pull request descriptions of each project, once another was chosen.
    pull_request_language: BTreeMap<String, String>,
    /// The next version of HoneyPot is downloaded before it is asked for.
    update_download: bool,
    /// The agents an update stopped go on by themselves.
    update_resume: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            point_pin: None,
            note_private: false,
            note_draft: None,
            quick_note: String::new(),
            point_task: None,
            last_task: None,
            shortcuts: BTreeMap::new(),
            appearance: Appearance::default(),
            last_recipe: None,
            agents_inbox: false,
            archived_agents: BTreeSet::new(),
            kept_agents: BTreeSet::new(),
            hidden_requests: BTreeSet::new(),
            tasks_folded: None,
            column_folded: None,
            drawer: Some(0),
            tasks_width: None,
            column_width: None,
            summary_width: None,
            review_files_width: None,
            review_files_folded: None,
            review_unified: false,
            reading_width: ReadingWidth::default(),
            last_seen: Vec::new(),
            groups_folded: Vec::new(),
            finished_folded: false,
            tree_open: BTreeMap::new(),
            your_turn_sort: Sort::default(),
            machines: Vec::new(),
            dictation: Choice::default(),
            board_list: false,
            list_filter: None,
            pull_request_language: BTreeMap::new(),
            update_download: true,
            update_resume: true,
        }
    }
}

/// Mock mode: choices last for the run only, the user's data folder is left alone.
pub fn keep_in_memory() {
    let mut st = state();
    st.path = None;
    st.loaded = true;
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
    save(st);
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
    save(st);
}
pub fn note_private() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.note_private
}
pub fn set_note_private(on: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.note_private = on;
    save(st);
}

pub fn note_draft() -> Option<NoteDraft> {
    let mut st = state();
    load(&mut st);
    st.prefs.note_draft.clone()
}

/// Not on the disk yet: `true` when there is something to write, which [`flush`] does.
pub fn set_note_draft(draft: Option<NoteDraft>) -> bool {
    let mut st = state();
    load(&mut st);
    if st.prefs.note_draft != draft {
        st.prefs.note_draft = draft;
        st.touch();
    }
    st.is_unwritten()
}

pub fn quick_note() -> String {
    let mut st = state();
    load(&mut st);
    st.prefs.quick_note.clone()
}

pub fn set_quick_note(keys: String) {
    let mut st = state();
    load(&mut st);
    st.prefs.quick_note = keys;
    save(st);
}

pub fn point_task() -> Option<String> {
    let mut st = state();
    load(&mut st);
    st.prefs.point_task.clone()
}

pub fn set_point_task(task: &str) {
    let mut st = state();
    load(&mut st);
    if st.prefs.point_task.as_deref() != Some(task) {
        st.prefs.point_task = Some(task.to_owned());
        save(st);
    }
}

pub fn last_task() -> Option<String> {
    let mut st = state();
    load(&mut st);
    st.prefs.last_task.clone()
}

pub fn set_last_task(task: &str) {
    let mut st = state();
    load(&mut st);
    st.prefs.last_task = Some(task.to_owned());
    save(st);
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
    save(st);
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
    save(st);
}

pub fn update_download() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.update_download
}

pub fn set_update_download(on: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.update_download = on;
    save(st);
}

pub fn update_resume() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.update_resume
}

pub fn set_update_resume(on: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.update_resume = on;
    save(st);
}

pub fn board_list() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.board_list
}

pub fn set_board_list(list: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.board_list = list;
    save(st);
}

/// The filter the list of the Board was left with.
pub fn list_filter() -> Option<Filter> {
    let mut st = state();
    load(&mut st);
    st.prefs.list_filter
}

pub fn set_list_filter(filter: Option<Filter>) {
    let mut st = state();
    load(&mut st);
    st.prefs.list_filter = filter;
    save(st);
}

/// The language chosen last for this project; `None`: the one of the app.
pub fn pull_request_language(project: &str) -> Option<String> {
    let mut st = state();
    load(&mut st);
    st.prefs.pull_request_language.get(project).cloned()
}

pub fn set_pull_request_language(project: &str, language: &str) {
    let mut st = state();
    load(&mut st);
    let languages = &mut st.prefs.pull_request_language;
    languages.insert(project.to_owned(), language.to_owned());
    save(st);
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
    save(st);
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
    save(st);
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
    save(st);
}

/// `read` gets the archived agents, then the workers brought back.
pub fn with_agent_archive<T>(
    read: impl FnOnce(&BTreeSet<AgentRef>, &BTreeSet<AgentRef>) -> T,
) -> T {
    let mut st = state();
    load(&mut st);
    read(&st.prefs.archived_agents, &st.prefs.kept_agents)
}

/// `worker`: it leaves the list by itself, unless it was brought back.
pub fn set_agent_archived(agent: &AgentRef, archived: bool, worker: bool) {
    let mut st = state();
    load(&mut st);
    if worker && !archived {
        st.prefs.kept_agents.insert(agent.clone());
    } else {
        st.prefs.kept_agents.remove(agent);
    }
    if archived {
        st.prefs.archived_agents.insert(agent.clone());
    } else {
        st.prefs.archived_agents.remove(agent);
    }
    save(st);
}

pub fn visible_requests(waits: honeypot_view::thread::Waits) -> honeypot_view::thread::Waits {
    let mut st = state();
    load(&mut st);
    waits.without_hidden(&st.prefs.hidden_requests)
}

pub fn hide_request(request: RequestId) {
    let mut st = state();
    load(&mut st);
    st.prefs.hidden_requests.insert(request);
    save(st);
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
    save(st);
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
    save(st);
}

pub fn review_files_folded() -> Option<bool> {
    let mut st = state();
    load(&mut st);
    st.prefs.review_files_folded
}

pub fn set_review_files_folded(folded: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.review_files_folded = Some(folded);
    save(st);
}

pub fn review_unified() -> bool {
    let mut st = state();
    load(&mut st);
    st.prefs.review_unified
}

pub fn set_review_unified(unified: bool) {
    let mut st = state();
    load(&mut st);
    st.prefs.review_unified = unified;
    save(st);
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
    save(st);
}

/// How wide the human wants this column.
pub fn side_width(side: Side) -> f32 {
    let mut st = state();
    load(&mut st);
    let width = match side {
        Side::Tasks => st.prefs.tasks_width,
        Side::Task => st.prefs.column_width,
        Side::Summary => st.prefs.summary_width,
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
        Side::Summary => st.prefs.summary_width = width,
        Side::ReviewFiles => st.prefs.review_files_width = width,
    }
}

/// Writes the widths, once the mouse let the edge go.
pub fn keep_side_widths() {
    save(state());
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
    save(st);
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
    save(st);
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
    writing::save_progress(st);
}

impl Prefs {
    /// A fold used to be written for every group at once, so the finished ones stayed open for who
    /// had touched any group. They fold once; what is opened after that stays open.
    fn fold_finished_once(&mut self) {
        if std::mem::replace(&mut self.finished_folded, true) {
            return;
        }
        if let Some(folded) = self.groups_folded.get_mut(group_place(Group::Closed)) {
            *folded = true;
        }
    }
}

fn folded_at_first(group: Group) -> bool {
    matches!(group, Group::Later | Group::Snoozed | Group::Closed)
}

/// Its place in the file: it never changes, whatever the order on screen.
fn group_place(group: Group) -> usize {
    match group {
        Group::YourTurn => 0,
        Group::Moving => 1,
        Group::Waiting => 2,
        Group::Later => 3,
        Group::Finished => 4,
        // 5 was "Finished earlier".
        Group::Closed => 6,
        Group::Snoozed => 7,
        Group::Pinned => 8,
    }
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
    for place in folds.len()..=group_place(group) {
        let there = Group::ALL.into_iter().find(|g| group_place(*g) == place);
        folds.push(there.is_some_and(folded_at_first));
    }
    folds[group_place(group)] = !open;
    save(st);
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
    save(st);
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
        assert!(group_open(Group::Finished));
        assert!(!group_open(Group::Closed) && !group_open(Group::Snoozed));
        set_group_open(Group::Snoozed, true);
        assert!(group_open(Group::Snoozed) && !group_open(Group::Closed));
        set_group_open(Group::Closed, true);
        assert!(group_open(Group::Closed) && group_open(Group::Finished));
        assert!(!group_open(Group::Later));
    }

    #[test]
    fn the_closed_tasks_fold_once() {
        let open = r#"{"groups_folded":[false,false,false,false,false,false,false,false]}"#;
        let mut prefs: Prefs = serde_json::from_str(open).unwrap();
        prefs.fold_finished_once();
        let closed = group_place(Group::Closed);
        assert!(prefs.groups_folded[closed]);
        assert!(!prefs.groups_folded[group_place(Group::Moving)]);
        // Opened by hand since: it stays open at the next start.
        prefs.groups_folded[closed] = false;
        let written = serde_json::to_string(&prefs).unwrap();
        let mut next: Prefs = serde_json::from_str(&written).unwrap();
        next.fold_finished_once();
        assert!(!next.groups_folded[closed]);
    }

    #[test]
    fn the_list_and_its_filter_come_back_at_the_next_start() {
        keep_in_memory();
        set_board_list(true);
        set_list_filter(Some(Filter::Blocked));
        set_pull_request_language("shop", "en");
        let written = serde_json::to_string(&state().prefs).unwrap();
        let read: Prefs = serde_json::from_str(&written).unwrap();
        assert!(read.board_list);
        assert_eq!(read.list_filter, Some(Filter::Blocked));
        assert_eq!(read.pull_request_language["shop"], "en");
        set_board_list(false);
        set_list_filter(None);
    }

    #[test]
    fn a_note_not_sent_comes_back_at_the_next_start() {
        keep_in_memory();
        let draft = NoteDraft {
            text: "The menu stays open".into(),
            new_task: false,
            task: Some("task-1".into()),
            private: true,
            spot: Some(KeptSpot {
                machine: Some("office".into()),
                project: Some("shop".into()),
            }),
        };
        set_note_draft(Some(draft.clone()));
        let written = serde_json::to_string(&state().prefs).unwrap();
        let read: Prefs = serde_json::from_str(&written).unwrap();
        assert_eq!(read.note_draft, Some(draft));
        // A note kept before its project was.
        let old: NoteDraft = serde_json::from_str(r#"{"text":"Menu","new_task":true}"#).unwrap();
        assert_eq!(old.spot, None);
        set_note_draft(None);
        assert_eq!(note_draft(), None);
    }

    #[test]
    fn archived_agents_are_kept_by_run_and_can_be_restored() {
        keep_in_memory();
        let agent = AgentRef {
            execution: "run-1".into(),
            agent: "dev".into(),
        };
        set_agent_archived(&agent, true, false);
        let written = serde_json::to_string(&state().prefs).unwrap();
        let read: Prefs = serde_json::from_str(&written).unwrap();
        assert!(read.archived_agents.contains(&agent));
        assert!(!read.archived_agents.contains(&AgentRef {
            execution: "run-2".into(),
            agent: "dev".into()
        }));
        set_agent_archived(&agent, false, false);
        assert!(with_agent_archive(
            |archive, kept| archive.is_empty() && kept.is_empty()
        ));
        // A worker is remembered as brought back, until it is archived again.
        set_agent_archived(&agent, false, true);
        assert!(with_agent_archive(|_, kept| kept.contains(&agent)));
        set_agent_archived(&agent, true, true);
        assert!(with_agent_archive(
            |archive, kept| archive.contains(&agent) && kept.is_empty()
        ));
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
}
