//! The words that filter the tasks, the same on the Board and in the list of the Thread: what was
//! typed, the machine chosen (`machine_filter`), the field, and the board they leave. Every screen
//! asks [`filtered`], so that the groups, the counts and the list always agree. What the words keep
//! is `honeypot_view::task_filter`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;

use crate::app::Shell;
use crate::prefs;
use crate::screens::machine_filter::{self, Shown};
use honeypot_client::Links;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme;
use honeypot_view::board::{Board, Group, Scene};
use honeypot_view::task_filter::{count, narrow, only_later, words};

#[derive(PartialEq)]
struct SidebarKey {
    revision: u64,
    second: i64,
    only: Option<Links>,
    machine: Shown,
    query: String,
}

#[derive(Default)]
struct Sidebar(RefCell<Option<(SidebarKey, Rc<Board>)>>);

impl Sidebar {
    fn get(&self, key: SidebarKey, build: impl FnOnce(&SidebarKey) -> Board) -> Rc<Board> {
        if let Some((previous, board)) = &*self.0.borrow()
            && *previous == key
        {
            return Rc::clone(board);
        }
        let board = Rc::new(build(&key));
        self.0.replace(Some((key, Rc::clone(&board))));
        board
    }
}

pub struct TaskFilter {
    sidebar: Sidebar,
    /// What is typed, as it is. Read it through [`filtered`].
    pub query: String,
    /// Read it through [`machine_filter::shown`].
    pub machine: Shown,
    input: Entity<InputState>,
    /// The groups folded (`false`) or opened since the words were typed.
    folds: HashMap<Group, bool>,
}

impl TaskFilter {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.filter.placeholder")));
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, input, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    shell.filter.query = input.read(cx).value().to_string();
                    shell.filter.folds.clear();
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            sidebar: Sidebar::default(),
            query: String::new(),
            machine: Shown::All,
            input,
            folds: HashMap::new(),
        }
    }

    /// The same words behind a field in the language just chosen.
    pub fn rebuilt(&self, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut new = Self::new(window, cx);
        new.write(&self.query, window, cx);
        new.machine = self.machine.clone();
        new
    }

    /// At least one word is typed.
    pub fn is_on(&self) -> bool {
        words(&self.query).next().is_some()
    }

    pub fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    pub fn take_keyboard(&self, window: &mut Window, cx: &mut App) {
        self.input.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn write(&mut self, query: &str, window: &mut Window, cx: &mut Context<Shell>) {
        self.query = query.to_owned();
        self.folds.clear();
        self.input
            .update(cx, |input, cx| input.set_value(query, window, cx));
    }
}

/// What the words of the tasks are made from, now.
pub fn scene(shell: &Shell) -> Scene<'_> {
    shell.store.scene()
}

/// The tasks beside an open one, narrowed like the ones of [`filtered`]. "Your turn" holds only
/// those where nothing goes on without the human.
pub fn beside(shell: &Shell) -> Rc<Board> {
    let scene = scene(shell);
    // Relative ages advance each second. Changing language rebuilds TaskFilter.
    let key = SidebarKey {
        revision: shell.store.board_revision,
        second: scene.now.as_second(),
        only: shell.only(),
        machine: machine_filter::shown(shell),
        query: shell.filter.query.clone(),
    };
    shell.filter.sidebar.get(key, |key| {
        let board = scene.board(key.only.as_ref());
        narrow(machine_filter::keep(shell, board), &key.query)
    })
}

/// The tasks linked to `only`, in their groups; `None`: every task.
pub fn board_of(shell: &Shell, only: Option<&Links>) -> Board {
    shell.store.scene().board(only)
}

/// The tasks of the chosen project or group and of the chosen machine, whatever is typed.
pub fn scoped(shell: &Shell) -> Board {
    machine_filter::keep(shell, board_of(shell, shell.only().as_ref()))
}

/// The tasks on screen: the ones of [`scoped`] that match the words typed.
pub fn filtered(shell: &Shell) -> Board {
    narrow(scoped(shell), &shell.filter.query)
}

/// A project, a group or a machine is chosen: tasks are hidden before any word is typed.
pub fn is_scoped(shell: &Shell) -> bool {
    // The window of a project hides nothing of what it is for.
    (shell.only().is_some() && shell.within.is_none()) || machine_filter::is_on(shell)
}

/// Does this group of `board`, the filtered one, show its tasks? While words filter, a group folded
/// before opens, or a task that matches would stay hidden. "For later" covers the others when it
/// opens: it does so by itself only when nothing else matches.
pub fn is_open(shell: &Shell, board: &Board, group: Group) -> bool {
    if !shell.filter.is_on() {
        return prefs::group_open(group);
    }
    let chosen = shell.filter.folds.get(&group).copied();
    chosen.unwrap_or_else(|| {
        let alone = || only_later(board);
        group != Group::Later || prefs::group_open(group) || alone()
    })
}

/// Opens a group or folds it. While words filter, that lasts as long as they do.
pub fn set_open(shell: &mut Shell, group: Group, open: bool) {
    if shell.filter.is_on() {
        shell.filter.folds.insert(group, open);
    } else {
        prefs::set_group_open(group, open);
    }
}

/// Takes the words, the project, the group and the machine off.
pub fn clear_all(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.filter.write("", window, cx);
    shell.filter.machine = Shown::All;
    shell.set_project(None, window, cx);
}

/// The field, with how many tasks match and the button that empties it once words are typed.
pub fn field(shell: &Shell, board: &Board, cx: &mut Context<Shell>) -> Div {
    let mut input = Input::new(&shell.filter.input)
        .prefix(icon_colored(
            AppIcon::Search,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .aria_label(tr("ui.filter.label"))
        .min_h(px(TALL));
    if shell.filter.is_on() {
        let clear = icon_button(
            "filter-clear",
            AppIcon::Close,
            tr("ui.filter.clear"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.filter.write("", window, cx);
            cx.notify();
        }));
        input = input.suffix(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(muted(trn("ui.filter.count", count(board))).whitespace_nowrap())
                .child(clear),
        );
    }
    div().min_w_0().child(input)
}

/// In place of the tasks when none matches the words: which filters, and how to take them off.
pub fn none(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let query = shell.filter.query.trim().to_owned();
    let machine = machine_filter::name(shell).map(|name| name.to_string());
    let scope: Vec<String> = shell.filter_name().into_iter().chain(machine).collect();
    let text = if scope.is_empty() {
        trf("ui.filter.none", &[("query", query)])
    } else {
        let scope = scope.join(", ");
        trf("ui.filter.none_in", &[("query", query), ("scope", scope)])
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .child(empty_state_icon(AppIcon::Search, text).flex_none())
        .child(clear_button(cx))
}

pub fn clear_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    button(
        "filters-clear",
        tr("ui.filter.clear_all"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, window, cx| clear_all(this, window, cx)))
}

#[cfg(test)]
mod sidebar_tests {
    use super::{Board, Links, Rc, Shown, Sidebar, SidebarKey};

    #[test]
    fn typing_reuses_the_sidebar_until_its_inputs_change() {
        let sidebar = Sidebar::default();
        let key = || SidebarKey {
            revision: 1,
            second: 50,
            only: None,
            machine: Shown::All,
            query: String::new(),
        };
        let build = |_: &SidebarKey| Board::default();
        let first = sidebar.get(key(), build);
        for _ in 0..100 {
            assert!(Rc::ptr_eq(
                &first,
                &sidebar.get(key(), |_| panic!("unexpected rebuild"))
            ));
        }
        for changed in [
            SidebarKey {
                revision: 2,
                ..key()
            },
            SidebarKey {
                second: 51,
                ..key()
            },
            SidebarKey {
                only: Some(Links::default()),
                ..key()
            },
            SidebarKey {
                machine: Shown::Here,
                ..key()
            },
            SidebarKey {
                query: "test".into(),
                ..key()
            },
        ] {
            let before = sidebar.get(key(), build);
            assert!(!Rc::ptr_eq(&before, &sidebar.get(changed, build)));
        }
    }
}
