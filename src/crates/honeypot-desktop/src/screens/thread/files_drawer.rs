//! The "Files" section: the folders where the task works, each with its tree, and a search over
//! all of them. A click on a file opens its tab.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::TaskId;

use super::{open_tab, reload, terminal};
use crate::app::Shell;
use crate::screens::machine_notice;
use honeypot_client::{ClientError, FolderEntry, FoundFile, PlaceFileChange, PlaceKind};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::explorer::{self, FileRow, RowKind, Spot};
use honeypot_view::tabs::Tab;

/// Every keystroke is not a search: it reads the disk.
const SEARCH_AFTER: Duration = Duration::from_millis(200);

/// What the human unfolded and looks for, for one task.
#[derive(Default)]
pub struct Explorer {
    open: HashSet<Spot>,
    folders: HashMap<Spot, Vec<FolderEntry>>,
    /// Created the first time the section shows.
    search: Option<Entity<InputState>>,
    /// Changes of the search field so far: only the last one starts a search.
    typed: usize,
    query: String,
    found: Option<Vec<FoundFile>>,
    /// The only place of the task was unfolded for the human.
    started: bool,
}

impl Explorer {
    pub(super) fn leave(&mut self) {
        self.folders.clear();
        self.found = None;
    }

    pub(super) fn say_hint(&self, window: &mut Window, cx: &mut App) {
        if let Some(search) = &self.search {
            super::home_state::say_hint(search, "ui.thread.files.search", window, cx);
        }
    }

    pub(super) fn unfold(&mut self, place: &str, folder: &str) {
        self.open.insert((place.to_owned(), folder.to_owned()));
    }
}

/// Reads the unfolded folders, or the answer of the search.
pub(super) fn read(shell: &mut Shell, task: &TaskId) {
    let client = shell.store.at(task).client.clone();
    let places = &shell.thread.places;
    let only = match places.as_slice() {
        [only] => Some(only.id.clone()),
        _ => None,
    };
    let known = |place: &str| places.iter().any(|p| p.id == place);
    let spots: Vec<Spot> = shell.thread.explorer().open.iter().cloned().collect();
    let (kept, gone): (Vec<Spot>, Vec<Spot>) = spots.into_iter().partition(|s| known(&s.0));
    let explorer = shell.thread.explorer_mut();
    if !explorer.started
        && let Some(only) = only
    {
        explorer.started = true;
        explorer.unfold(&only, "");
    }
    for spot in gone {
        explorer.folders.remove(&spot);
    }
    if !explorer.query.is_empty() {
        let read = client.find_files(task, &explorer.query);
        if let Some(found) = shell.store.keep(read) {
            shell.thread.explorer_mut().found = Some(found);
        }
        return;
    }
    let first = explorer.open.iter().filter(|s| s.1.is_empty()).cloned();
    let spots: HashSet<Spot> = kept.into_iter().chain(first).collect();
    for spot in spots {
        match client.folder(task, &spot.0, &spot.1) {
            Ok(entries) => {
                shell.thread.explorer_mut().folders.insert(spot, entries);
            }
            // An agent deleted this folder: it is no error, it folds.
            Err(ClientError::Api { code, .. }) if code == "unknown_folder" => {
                let explorer = shell.thread.explorer_mut();
                explorer.open.remove(&spot);
                explorer.folders.remove(&spot);
            }
            Err(error) => {
                shell.store.keep::<()>(Err(error));
            }
        }
    }
}

/// Makes the search field the first time the section shows.
pub(super) fn prepare(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.thread.explorer().search.is_some() {
        return;
    }
    let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.thread.files.search")));
    cx.subscribe_in(
        &input,
        window,
        |shell: &mut Shell, input, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                let query = input.read(cx).value().trim().to_string();
                typed(shell, query, cx);
            }
        },
    )
    .detach();
    shell.thread.explorer_mut().search = Some(input);
}

/// Searches once the human stops typing.
fn typed(shell: &mut Shell, query: String, cx: &mut Context<Shell>) {
    let task = shell.thread.task.clone();
    let explorer = shell.thread.explorer_mut();
    explorer.typed += 1;
    let typed = explorer.typed;
    if query.is_empty() {
        look_for(shell, query, cx);
        return;
    }
    cx.spawn(async move |this, cx| {
        cx.background_executor().timer(SEARCH_AFTER).await;
        let _ = this.update(cx, |shell, cx| {
            if shell.thread.task == task && shell.thread.explorer().typed == typed {
                look_for(shell, query, cx);
            }
        });
    })
    .detach();
}

pub(super) fn look_for(shell: &mut Shell, query: String, cx: &mut Context<Shell>) {
    let explorer = shell.thread.explorer_mut();
    if query.is_empty() {
        explorer.found = None;
    }
    explorer.query = query;
    reload(shell);
    cx.notify();
}

/// The body of the section.
pub(super) fn files(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let explorer = shell.thread.explorer();
    let searching = !explorer.query.is_empty();
    let rows = if searching {
        explorer::found(
            &shell.thread.places,
            explorer.found.as_deref().unwrap_or_default(),
        )
    } else {
        explorer::tree(&shell.thread.places, &explorer.open, &explorer.folders)
    };
    let nothing = if !rows.is_empty() {
        None
    } else if searching {
        explorer
            .found
            .is_some()
            .then_some("ui.thread.files.not_found")
    } else {
        shell.thread.places_read.then_some("ui.thread.files.none")
    };
    let search = explorer.search.as_ref().map(|input| {
        div().flex_none().px(px(10.)).pb_2().child(
            Input::new(input)
                .small()
                .cleanable(true)
                .prefix(icon_colored(
                    AppIcon::Search,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                )),
        )
    });
    let there = machine_notice::open_place(shell).map(|away| {
        let name = away.name().to_owned();
        let text = trf("ui.machines.thread.files_there", &[("name", name)]);
        muted(text).flex_none().px(px(14.)).pb_2()
    });
    let count = rows.len();
    let rows = Rc::new(rows);
    let list = uniform_list(
        if searching { "files-found" } else { "files" },
        count,
        cx.processor(move |shell, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|ix| rows.get(ix).map(|row| row_view(shell, ix, row, cx)))
                .collect::<Vec<_>>()
        }),
    )
    .flex_1()
    .min_h_0()
    .px(px(10.));
    div()
        .id("files-section")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .children(there)
        .children(search)
        .child(match nothing {
            Some(key) => muted(tr(key)).px(px(18.)).py_1().into_any_element(),
            None => list.into_any_element(),
        })
}

fn row_view(shell: &Shell, ix: usize, row: &FileRow, cx: &mut Context<Shell>) -> Stateful<Div> {
    let tab = Tab::File {
        place: row.spot.0.clone(),
        path: row.spot.1.clone(),
    };
    let file = row.kind == RowKind::File;
    let root = matches!(row.kind, RowKind::Place(_));
    let selected = file && *shell.thread.tabs().active() == tab;
    let sign = match row.kind {
        RowKind::Place(PlaceKind::Worktree) => AppIcon::Branch,
        RowKind::Place(PlaceKind::Project) => AppIcon::Folder,
        RowKind::Folder { open: true } => AppIcon::FolderOpen,
        RowKind::Folder { open: false } => AppIcon::Folder,
        RowKind::File => AppIcon::FileRead,
    };
    let color = match row.change {
        Some(PlaceFileChange::Conflicted) => theme::DANGER,
        Some(_) => theme::LINK,
        None if row.ignored => theme::TEXT_SUBTLE,
        None => theme::TEXT,
    };
    let mut name = div()
        .flex_none()
        .max_w_full()
        .truncate()
        .child(row.name.clone());
    if root {
        name = name.flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD);
    } else if row.at.is_none() {
        name = name.flex_1().min_w_0();
    }
    if row.change == Some(PlaceFileChange::Deleted) {
        name = name.line_through();
    }
    let end = if root {
        (row.changed > 0).then(|| {
            with_tooltip(
                div()
                    .id(("changed", ix))
                    .text_color(c(theme::LINK))
                    .child(row.changed.to_string()),
                trn("ui.thread.files.changed", row.changed),
            )
        })
    } else {
        row.change.filter(|_| file).map(|change| {
            div()
                .id(("changed", ix))
                .child(explorer::change_label(change))
        })
    };
    let chevron = (!file).then(|| {
        icon_colored(
            if row.open {
                AppIcon::ChevronDown
            } else {
                AppIcon::ChevronRight
            },
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )
    });
    // A file lines up with the icon of the folders beside it, not with their chevron.
    let blank = (file && row.at.is_none()).then(|| div().flex_none().w(px(ICON_SMALL)));
    let group = SharedString::from(format!("file-row-{ix}"));
    let terminal = (!file)
        .then(|| terminal_icon(shell, ix, row, &group, cx))
        .flatten();
    let spot = row.spot.clone();
    let mut item = focusable(
        div()
            .id(("file-row", ix))
            .group(group)
            .flex()
            .w_full()
            .items_center()
            .gap_1p5()
            .h(px(32.))
            .pl(px(8. + 14. * row.depth as f32))
            .pr(px(8.))
            .rounded(theme::radius_small())
            .text_color(c(color))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(row.name.clone())
            .on_click(cx.listener(move |this, _, _, cx| {
                if file {
                    open_tab(this, tab.clone(), cx);
                    return;
                }
                let open = &mut this.thread.explorer_mut().open;
                if !open.remove(&spot) {
                    open.insert(spot.clone());
                }
                reload(this);
                cx.notify();
            })),
    )
    .children(blank)
    .children(chevron)
    .child(icon(sign, ICON_SMALL))
    .child(name)
    .children(row.at.clone().map(|at| {
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(at)
    }))
    .children(terminal)
    .children(end.map(|end| end.flex_none().text_size(theme::text_meta())));
    if !file {
        item = item.aria_expanded(row.open);
    }
    if selected {
        item.bg(c(theme::SURFACE_MUTED))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        item.hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}

/// Opens a terminal in the folder of a line. Always there on a place; on a folder inside it, only
/// under the pointer or with the focus.
fn terminal_icon(
    shell: &Shell,
    ix: usize,
    row: &FileRow,
    group: &SharedString,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let (place, folder) = &row.spot;
    if machine_notice::open_place(shell).is_some() {
        return None;
    }
    if !shell.thread.places.iter().any(|p| p.id == *place) {
        return None;
    }
    let (place, folder) = (place.clone(), folder.clone());
    let button = icon_button(
        ("file-terminal", ix),
        AppIcon::Terminal,
        tr("ui.icons.open_terminal"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        // Not a click on the line: the folder stays as it is.
        cx.stop_propagation();
        terminal::open_in(this, &place, &folder, cx);
    }));
    Some(match row.kind {
        RowKind::Place(_) => button,
        _ => button
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .focus_visible(|s| theme::focus_ring(s).opacity(1.)),
    })
}
