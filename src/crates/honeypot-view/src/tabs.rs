//! The tabs of a task: what is open, in which pane, and what each click changes.
//!
//! The first pane starts with [`Tab::Home`], which never closes. A thing is open once: opening
//! it again shows its tab, wherever it is.

use honeypot_core::AgentRef;

/// Panes side by side, at most.
pub const MAX_PANES: usize = 4;

/// What a tab shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Tab {
    /// The task itself: progress, description, conversation.
    Home,
    /// What the team did. There as long as the team is over ([`Tabs::with_team`]): the human
    /// does not open nor close it.
    Team,
    Agent(AgentRef),
    /// One more agent, not started yet: the first message of the human starts it.
    NewAgent,
    /// A document of the task, by name.
    Document(String),
    /// A file of a project or of a worktree.
    File {
        place: String,
        path: String,
    },
    /// A shell in a folder of a place. `number`: tells apart the ones of the same folder.
    Terminal {
        place: String,
        folder: String,
        number: u32,
    },
}

/// The name of the tab of a terminal: its folder, or the last part of its place (`fix/login`).
pub fn terminal_name(place: &str, folder: &str, number: u32) -> String {
    let path = if folder.is_empty() { place } else { folder };
    let name = path.rsplit('/').next().unwrap_or(path);
    if number > 1 {
        format!("{name} {number}")
    } else {
        name.to_owned()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pane {
    /// Never empty in a side pane; without the home tab, which is not in the list.
    pub tabs: Vec<Tab>,
    /// The tab on screen; `None`: the home tab (first pane only).
    on: Option<usize>,
}

impl Pane {
    pub fn active(&self) -> &Tab {
        self.on
            .and_then(|ix| self.tabs.get(ix))
            .unwrap_or(&Tab::Home)
    }

    /// Where the tab on screen is in the list; `None`: the home tab.
    pub fn active_index(&self) -> Option<usize> {
        self.on
    }
}

/// The tabs of one task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tabs {
    panes: Vec<Pane>,
    focus: usize,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            panes: vec![Pane::default()],
            focus: 0,
        }
    }
}

impl Tabs {
    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    /// The pane that gets the next tab.
    pub fn focus(&self) -> usize {
        self.focus
    }

    pub fn set_focus(&mut self, pane: usize) {
        self.focus = pane.min(self.panes.len() - 1);
    }

    /// The tab on screen in the pane with the focus.
    pub fn active(&self) -> &Tab {
        self.panes[self.focus].active()
    }

    /// The tabs on screen, one per pane.
    pub fn visible(&self) -> impl Iterator<Item = &Tab> {
        self.panes.iter().map(Pane::active)
    }

    /// Every tab but the home one.
    pub fn open(&self) -> impl Iterator<Item = &Tab> {
        self.panes.iter().flat_map(|pane| &pane.tabs)
    }

    /// The first terminal open in this folder.
    pub fn terminal_in(&self, place: &str, folder: &str) -> Option<Tab> {
        let number = self.terminal_numbers(place, folder).min()?;
        Some(terminal(place, folder, number))
    }

    /// One more terminal in this folder, with the first free number.
    pub fn new_terminal(&self, place: &str, folder: &str) -> Tab {
        let taken: Vec<u32> = self.terminal_numbers(place, folder).collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        terminal(place, folder, number)
    }

    fn terminal_numbers(&self, at: &str, inside: &str) -> impl Iterator<Item = u32> {
        self.open().filter_map(move |tab| match tab {
            Tab::Terminal {
                place,
                folder,
                number,
            } if place == at && folder == inside => Some(*number),
            _ => None,
        })
    }

    fn find(&self, tab: &Tab) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(pane, p)| {
            let ix = p.tabs.iter().position(|t| t == tab)?;
            Some((pane, ix))
        })
    }

    /// Shows `tab`: where it is already open, else in a new tab of the pane with the focus.
    pub fn show(&mut self, tab: Tab) {
        if tab == Tab::Home {
            self.focus = 0;
            self.panes[0].on = None;
            return;
        }
        if let Some((pane, ix)) = self.find(&tab) {
            self.focus = pane;
            self.panes[pane].on = Some(ix);
            return;
        }
        let pane = &mut self.panes[self.focus];
        pane.tabs.push(tab);
        pane.on = Some(pane.tabs.len() - 1);
    }

    /// Puts `new` where `old` was, and leaves alone what is on screen. Nothing when `old` was
    /// closed meanwhile.
    pub fn replace(&mut self, old: &Tab, new: Tab) {
        let Some((pane, ix)) = self.find(old) else {
            return;
        };
        if self.find(&new).is_some() {
            self.close(old);
        } else {
            self.panes[pane].tabs[ix] = new;
        }
    }

    /// Puts the tab of the team first, or takes it away. It does not come to the front by
    /// itself.
    pub fn with_team(&mut self, there: bool) {
        match (self.find(&Tab::Team), there) {
            (None, true) => {
                let first = &mut self.panes[0];
                first.tabs.insert(0, Tab::Team);
                first.on = first.on.map(|ix| ix + 1);
            }
            (Some(_), false) => self.remove(&Tab::Team),
            _ => {}
        }
    }

    /// Closes `tab`; its left neighbour takes its place. A side pane left empty goes away.
    pub fn close(&mut self, tab: &Tab) {
        if *tab != Tab::Team {
            self.remove(tab);
        }
    }

    fn remove(&mut self, tab: &Tab) {
        let Some((pane, ix)) = self.find(tab) else {
            return;
        };
        self.panes[pane].tabs.remove(ix);
        if pane > 0 && self.panes[pane].tabs.is_empty() {
            self.remove_pane(pane);
            return;
        }
        let home = pane == 0;
        let p = &mut self.panes[pane];
        p.on = match p.on {
            Some(on) if on > ix => Some(on - 1),
            Some(on) if on == ix && ix > 0 => Some(ix - 1),
            Some(on) if on == ix => (!home).then_some(0),
            on => on,
        };
    }

    fn remove_pane(&mut self, pane: usize) {
        self.panes.remove(pane);
        if self.focus >= pane {
            self.focus = self.focus.saturating_sub(1);
        }
    }

    /// The tab on screen in `pane` may go to a pane of its own. Not the home tab, nor the only
    /// tab of a side pane: nothing would change.
    pub fn can_split(&self, pane: usize) -> bool {
        self.panes.len() < MAX_PANES
            && self
                .panes
                .get(pane)
                .is_some_and(|p| *p.active() != Tab::Home && (pane == 0 || p.tabs.len() > 1))
    }

    /// Puts the tab on screen in `pane` beside the others.
    pub fn split(&mut self, pane: usize) {
        if !self.can_split(pane) {
            return;
        }
        let tab = self.panes[pane].active().clone();
        self.remove(&tab);
        self.panes.push(Pane {
            tabs: vec![tab],
            on: Some(0),
        });
        self.focus = self.panes.len() - 1;
    }

    /// Puts the tabs of a side pane back with those of the first one.
    pub fn join(&mut self, pane: usize) {
        if pane == 0 || pane >= self.panes.len() {
            return;
        }
        let back = self.panes.remove(pane);
        let first = &mut self.panes[0];
        let start = first.tabs.len();
        first.on = back.on.map(|ix| start + ix);
        first.tabs.extend(back.tabs);
        self.focus = 0;
    }

    /// The next (`1`) or the previous (`-1`) tab of the pane with the focus, in a loop.
    pub fn step(&mut self, step: isize) {
        let home = usize::from(self.focus == 0);
        let pane = &mut self.panes[self.focus];
        let count = (pane.tabs.len() + home) as isize;
        let at = pane.on.map_or(0, |ix| ix + home) as isize;
        let next = (at + step).rem_euclid(count.max(1)) as usize;
        pane.on = next.checked_sub(home);
    }

    /// The panes in two columns: 1; 1 | 2; 1 | 2 over 3; 1 over 3 | 2 over 4.
    pub fn columns(&self) -> Vec<Vec<usize>> {
        match self.panes.len() {
            1 => vec![vec![0]],
            2 => vec![vec![0], vec![1]],
            3 => vec![vec![0], vec![1, 2]],
            _ => vec![vec![0, 2], vec![1, 3]],
        }
    }
}

fn terminal(place: &str, folder: &str, number: u32) -> Tab {
    Tab::Terminal {
        place: place.into(),
        folder: folder.into(),
        number,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_has_as_many_terminals_as_wanted() {
        let mut tabs = Tabs::default();
        assert_eq!(tabs.terminal_in("w", "src"), None);
        for number in 1..=3 {
            let tab = tabs.new_terminal("w", "src");
            assert_eq!(tab, terminal("w", "src", number));
            tabs.show(tab);
        }
        assert_eq!(tabs.new_terminal("w", ""), terminal("w", "", 1));
        tabs.close(&terminal("w", "src", 1));
        assert_eq!(tabs.terminal_in("w", "src"), Some(terminal("w", "src", 2)));
        assert_eq!(tabs.new_terminal("w", "src"), terminal("w", "src", 1));
    }

    #[test]
    fn a_terminal_has_the_name_of_its_folder() {
        assert_eq!(terminal_name("fix/login", "", 1), "login");
        assert_eq!(terminal_name("site", "src/pages", 1), "pages");
        assert_eq!(terminal_name("site", "", 2), "site 2");
    }

    fn doc(name: &str) -> Tab {
        Tab::Document(name.into())
    }

    fn names(tabs: &Tabs) -> Vec<Vec<String>> {
        tabs.panes()
            .iter()
            .map(|p| {
                p.tabs
                    .iter()
                    .map(|t| match t {
                        Tab::Document(name) => name.clone(),
                        _ => "?".into(),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_thing_is_open_once_and_home_never_closes() {
        let mut tabs = Tabs::default();
        assert_eq!(tabs.active(), &Tab::Home);
        tabs.show(doc("a"));
        tabs.show(doc("b"));
        tabs.show(doc("a"));
        assert_eq!(names(&tabs), [["a", "b"]]);
        assert_eq!(tabs.active(), &doc("a"));
        tabs.show(Tab::Home);
        assert_eq!(tabs.active(), &Tab::Home);
        tabs.close(&Tab::Home);
        assert_eq!(names(&tabs), [["a", "b"]]);
    }

    #[test]
    fn closing_shows_the_neighbour_then_home() {
        let mut tabs = Tabs::default();
        for name in ["a", "b", "c"] {
            tabs.show(doc(name));
        }
        tabs.close(&doc("a"));
        assert_eq!(tabs.active(), &doc("c"));
        tabs.close(&doc("c"));
        assert_eq!(tabs.active(), &doc("b"));
        tabs.close(&doc("b"));
        assert_eq!(tabs.active(), &Tab::Home);
    }

    #[test]
    fn a_tab_goes_beside_and_comes_back() {
        let mut tabs = Tabs::default();
        assert!(!tabs.can_split(0), "home stays in place");
        for name in ["a", "b", "c", "d"] {
            tabs.show(doc(name));
        }
        tabs.split(0);
        assert_eq!(names(&tabs), [vec!["a", "b", "c"], vec!["d"]]);
        assert_eq!(tabs.focus(), 1);
        assert!(!tabs.can_split(1), "alone in its pane");
        // A new tab opens where the human is.
        tabs.show(doc("e"));
        assert_eq!(names(&tabs)[1], ["d", "e"]);
        tabs.join(1);
        assert_eq!(names(&tabs), [["a", "b", "c", "d", "e"]]);
        assert_eq!(tabs.active(), &doc("e"));
    }

    #[test]
    fn no_more_than_four_panes_and_an_empty_one_goes_away() {
        let mut tabs = Tabs::default();
        for name in ["a", "b", "c", "d"] {
            tabs.show(doc(name));
        }
        for _ in 0..3 {
            tabs.set_focus(0);
            tabs.split(0);
        }
        assert_eq!(tabs.panes().len(), 4);
        assert!(!tabs.can_split(0));
        assert_eq!(tabs.columns(), [vec![0, 2], vec![1, 3]]);
        tabs.close(&doc("c"));
        assert_eq!(names(&tabs), [["a"], ["d"], ["b"]]);
        assert_eq!(tabs.columns(), [vec![0], vec![1, 2]]);
    }

    #[test]
    fn the_team_has_the_first_tab_and_no_cross() {
        let mut tabs = Tabs::default();
        tabs.show(doc("a"));
        tabs.with_team(true);
        tabs.with_team(true);
        assert_eq!(names(&tabs), [["?", "a"]]);
        assert_eq!(tabs.active(), &doc("a"), "it does not come to the front");
        tabs.close(&Tab::Team);
        assert_eq!(names(&tabs), [["?", "a"]]);
        tabs.show(Tab::Team);
        tabs.split(0);
        assert_eq!(names(&tabs), [["a"], ["?"]]);
        tabs.with_team(false);
        assert_eq!(names(&tabs), [["a"]]);
    }

    #[test]
    fn the_keyboard_goes_round_the_tabs_of_a_pane() {
        let mut tabs = Tabs::default();
        tabs.show(doc("a"));
        tabs.show(doc("b"));
        tabs.step(1);
        assert_eq!(tabs.active(), &Tab::Home);
        tabs.step(-1);
        assert_eq!(tabs.active(), &doc("b"));
        tabs.split(0);
        tabs.step(1);
        assert_eq!(tabs.active(), &doc("b"), "alone: it stays");
    }

    #[test]
    fn the_agent_takes_the_place_of_the_tab_that_started_it() {
        let agent = Tab::Agent(AgentRef {
            execution: "e".into(),
            agent: "dev-1".into(),
        });
        let mut tabs = Tabs::default();
        tabs.show(Tab::NewAgent);
        tabs.show(Tab::Document("plan".into()));
        tabs.replace(&Tab::NewAgent, agent.clone());
        assert_eq!(tabs.panes()[0].tabs[0], agent);
        // The human went to read something else: it stays on screen.
        assert_eq!(tabs.active(), &Tab::Document("plan".into()));
        tabs.close(&agent);
        tabs.replace(&Tab::NewAgent, agent.clone());
        assert!(tabs.open().all(|tab| *tab != agent));
    }
}
