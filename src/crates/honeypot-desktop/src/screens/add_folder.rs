//! A folder dropped on the window becomes a project. While it is over the window a line says so;
//! once dropped, a dialog asks for the name and the group. Dropped on a group of the Projects
//! view, that group is already chosen. Several folders make one project each.

use std::path::PathBuf;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId};

use crate::app::Shell;
use crate::screens::link_picker::{self, picked, tree_menu, tree_row};
use crate::screens::pickers::{Menu, below, menu_title};
use crate::screens::project_form::{field_error, labelled, set_text, text_input};
use crate::screens::{onboarding, projects, settings};
use honeypot_client::config::{ConfigDiagnostic, ProjectConfigDraft, RepoDraft, WriteOutcome};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::dropped_folder::{folders, in_git, name_of, same_folder};
use honeypot_view::namesakes;
use honeypot_view::project_picker::{self, Unfolded};
use honeypot_view::project_tree::Node;

#[derive(Default)]
pub struct AddFolderState {
    /// The folders held over the window (empty: only files). `None`: nothing is held.
    held: Option<Vec<PathBuf>>,
    dialog: Option<Dialog>,
}

struct Dialog {
    folders: Vec<Folder>,
    group: Option<GroupId>,
    busy: bool,
}

/// One folder, one project to create.
struct Folder {
    path: PathBuf,
    name: Entity<InputState>,
    /// The project that works in it already.
    known: Option<String>,
    git: bool,
    error: Option<SharedString>,
}

impl AddFolderState {
    /// Is a folder held over the window (and not only files)?
    pub fn holds_folder(&self) -> bool {
        self.held.as_ref().is_some_and(|held| !held.is_empty())
    }
}

/// Esc. `true` when the dialog closed.
pub fn close(shell: &mut Shell) -> bool {
    let idle = shell.add_folder.dialog.as_ref().is_some_and(|d| !d.busy);
    if idle {
        shell.add_folder.dialog = None;
    }
    idle
}

/// Makes the window take folders. A screen that takes files, or a group, answers before it.
pub fn target(root: Stateful<Div>, cx: &mut Context<Shell>) -> Stateful<Div> {
    root.on_drag_move(
        cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
            if this.add_folder.held.is_none() {
                // Read once: the disk is asked what is a folder.
                this.add_folder.held = Some(folders(event.drag(cx).paths()));
            }
            // The line under the mouse, if any, says it again right after.
            this.tree.over = None;
            cx.notify();
        }),
    )
    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
        propose(this, paths, None, window, cx);
    }))
}

/// Asks to add the folders among `paths`, in `group`. Files alone do nothing.
pub fn propose(
    shell: &mut Shell,
    paths: &ExternalPaths,
    group: Option<GroupId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.add_folder.held = None;
    shell.tree.over = None;
    cx.notify();
    let found = folders(paths.paths());
    if onboarding::shows_guide(shell) {
        onboarding::add_folders(shell, found, cx);
        return;
    }
    if found.is_empty() || shell.add_folder.dialog.is_some() {
        return;
    }
    let folders: Vec<Folder> = found
        .iter()
        .map(|path| Folder {
            path: path.clone(),
            name: name_field(name_of(path), window, cx),
            known: None,
            git: true,
            error: None,
        })
        .collect();
    folders[0].name.update(cx, |i, cx| i.focus(window, cx));
    shell.add_folder.dialog = Some(Dialog {
        folders,
        group,
        busy: false,
    });
    look_at(shell, found, window, cx);
}

fn name_field(name: String, window: &mut Window, cx: &mut Context<Shell>) -> Entity<InputState> {
    let input = text_input(tr("ui.project.name_placeholder"), window, cx);
    set_text(&input, name, window, cx);
    cx.subscribe_in(
        &input,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                add(shell, window, cx);
            }
        },
    )
    .detach();
    input
}

/// Looks, off the screen, for what is worth saying of each folder.
fn look_at(shell: &mut Shell, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Shell>) {
    let projects: Vec<(ProjectId, String)> = shell
        .store
        .projects
        .iter()
        .map(|p| (p.id.clone(), shell.store.project_name(&p.id)))
        .collect();
    shell.call(
        window,
        cx,
        move |client| {
            let mut used: Vec<(PathBuf, String)> = Vec::new();
            for (id, name) in projects {
                // A project whose file cannot be read says nothing here.
                let repos = client.project_config(&id).map(|file| file.config.repos);
                let repos = repos.unwrap_or_default().into_iter();
                used.extend(repos.map(|repo| (repo.path.into(), name.clone())));
            }
            let seen = paths.into_iter().map(|path| {
                let known = used.iter().find(|(repo, _)| same_folder(repo, &path));
                let known = known.map(|(_, name)| name.clone());
                (in_git(&path), known, path)
            });
            Ok(seen.collect::<Vec<_>>())
        },
        |shell, seen, _, cx| {
            let folders = shell.add_folder.dialog.iter_mut();
            for folder in folders.flat_map(|d| d.folders.iter_mut()) {
                if let Some((git, known, _)) = seen.iter().find(|(_, _, p)| *p == folder.path) {
                    folder.git = *git;
                    folder.known = known.clone();
                }
            }
            cx.notify();
        },
    );
}

pub(crate) fn draft(name: String, path: &std::path::Path) -> ProjectConfigDraft {
    ProjectConfigDraft {
        name,
        repos: vec![RepoDraft {
            name: name_of(path),
            path: path.display().to_string(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

pub(crate) fn why(
    outcome: ClientResult<WriteOutcome<ProjectId>>,
) -> Result<ProjectId, SharedString> {
    let taken = || Err(tr("ui.folder.name_taken"));
    match outcome {
        Ok(WriteOutcome::Saved(id)) => Ok(id),
        Ok(WriteOutcome::Conflict { .. }) => taken(),
        Err(ClientError::Api { code, .. }) if code == "config_exists" => taken(),
        Ok(WriteOutcome::Invalid(why)) => {
            let why: Vec<String> = why.iter().map(ConfigDiagnostic::text).collect();
            Err(why.join(" ").into())
        }
        Err(error) => Err(error.to_string().into()),
    }
}

fn add(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.add_folder.dialog.as_mut().filter(|d| !d.busy) else {
        return;
    };
    cx.notify();
    let (projects, tree) = (&shell.store.projects, &shell.store.tree);
    let mut wanted: Vec<(String, PathBuf)> = Vec::new();
    for folder in &mut dialog.folders {
        let name = folder.name.read(cx).value().trim().to_owned();
        let twin = |(other, _): &(String, PathBuf)| other.to_lowercase() == name.to_lowercase();
        folder.error = if name.is_empty() {
            Some(tr("ui.folder.need_name"))
        } else if wanted.iter().any(twin)
            || namesakes::is_taken(&name, dialog.group.as_ref(), projects, tree)
        {
            Some(tr("ui.folder.name_taken"))
        } else {
            None
        };
        wanted.push((name, folder.path.clone()));
    }
    if dialog.folders.iter().any(|f| f.error.is_some()) {
        return;
    }
    dialog.busy = true;
    let group = dialog.group.clone();
    let into = group.clone();
    shell.call(
        window,
        cx,
        move |client| {
            let mut placed = Ok(());
            let mut done = Vec::new();
            for (name, path) in wanted {
                let created = client.create_project(None, &draft(name.clone(), &path));
                if let (Ok(WriteOutcome::Saved(id)), Some(group)) = (&created, &into) {
                    placed = placed.and(client.place_project(id, Some(group)));
                }
                done.push((name, path, created));
            }
            Ok((done, placed))
        },
        move |shell, (done, placed), window, cx| {
            cx.notify();
            // The projects exist: only their place is wrong, and the banner says so.
            let group = shell.store.acted(placed).and(group);
            let mut added = Vec::new();
            for (name, path, created) in done {
                let Some(dialog) = shell.add_folder.dialog.as_mut() else {
                    break;
                };
                match why(created) {
                    Ok(_) => {
                        dialog.folders.retain(|f| f.path != path);
                        added.push(name);
                    }
                    Err(error) => {
                        if let Some(folder) = dialog.folders.iter_mut().find(|f| f.path == path) {
                            folder.error = Some(error);
                        }
                    }
                }
            }
            if let Some(dialog) = shell.add_folder.dialog.as_mut() {
                dialog.busy = false;
                // Those refused stay, with the reason.
                if !dialog.folders.is_empty() {
                    return;
                }
            }
            shell.add_folder.dialog = None;
            projects::show_added(shell, added, group, window, cx);
        },
    );
}

/// Goes on in the full form, with what is written here.
fn more(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.add_folder.dialog.as_ref().filter(|d| !d.busy) else {
        return;
    };
    let [folder] = dialog.folders.as_slice() else {
        return;
    };
    let name = folder.name.read(cx).value().trim().to_owned();
    let draft = draft(name, &folder.path);
    let group = dialog.group.clone();
    // Behind the question about unsaved changes, if it comes, the dialog would hide it.
    if settings::open_create_with(shell, &draft, group, window, cx) {
        shell.add_folder.dialog = None;
    }
}

/// The line shown while a folder is over the window. Drawn under the dialogs: nothing can be
/// dropped while one is open. It does not wait for a hover style: GPUI gives none when the last
/// thing the person did was to type.
pub fn hint(shell: &mut Shell, cx: &mut Context<Shell>) -> Option<Div> {
    if !cx.has_active_drag() {
        shell.add_folder.held = None;
    }
    let held = shell.add_folder.held.as_ref()?;
    if onboarding::shows_guide(shell) && !onboarding::takes_folders(shell) {
        return None;
    }
    let text = match held.as_slice() {
        [] => return None,
        [one] => trf("ui.folder.hint", &[("name", name_of(one))]),
        many => trn("ui.folder.hints", many.len()),
    };
    let line = div()
        .flex()
        .items_center()
        .gap_2()
        .max_w(relative(0.8))
        .px_4()
        .py_3()
        .rounded(theme::radius())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
        .shadow(theme::shadow_floating())
        .child(icon_colored(AppIcon::FolderAdd, ICON, theme::ON_INVERSE))
        .child(div().min_w_0().truncate().child(text));
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_end()
            .justify_center()
            .pb(px(28.))
            .border_2()
            .border_color(c(theme::TEXT))
            .child(line),
    )
}

fn group_field(shell: &Shell, dialog: &Dialog, cx: &mut Context<Shell>) -> Div {
    let tree = &shell.store.tree;
    let (sign, name) = match &dialog.group {
        Some(id) => {
            let path = tree.path(id).into_iter().filter_map(|g| tree.name(g));
            (AppIcon::Folder, path.collect::<Vec<_>>().join(" / ").into())
        }
        None => (AppIcon::NavProjects, tr("ui.tree.move.outside")),
    };
    let open = shell.open_menu == Some(Menu::FolderGroup);
    let label = tr("ui.folder.group");
    let field = focusable(
        div()
            .id("folder-group")
            .flex()
            .items_center()
            .gap_2()
            .h(px(TALL))
            .px_3()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{label} : {name}"))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .child(icon_colored(sign, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )),
    )
    .on_click(cx.listener(|this, _, window, cx| {
        this.open_menu = Some(Menu::FolderGroup);
        link_picker::start_search(this, window, cx);
        cx.notify();
    }));
    let menu = open.then(|| group_menu(shell, dialog, cx));
    labelled(
        label,
        None,
        div().relative().child(field).children(menu),
        Vec::new(),
    )
}

fn group_menu(shell: &Shell, dialog: &Dialog, cx: &mut Context<Shell>) -> Div {
    let query = shell.picker_search.read(cx).value();
    let mut places = Vec::new();
    if query.trim().is_empty() {
        let outside = tr("ui.tree.move.outside").to_string();
        places.push((0, None, outside, AppIcon::NavProjects));
    }
    let groups = project_picker::lines(
        &shell.store.tree,
        &[],
        &Links::default(),
        &query,
        Unfolded::All,
    );
    for line in groups {
        if let Node::Group(id) = line.node {
            places.push((line.depth, Some(id), line.name, AppIcon::Folder));
        }
    }
    let mut rows = div();
    if places.is_empty() {
        rows = rows.child(menu_title(tr("ui.folder.no_group")));
    }
    for (depth, group, name, sign) in places {
        let key = group.as_ref().map(|id| id.to_string());
        let id = format!("folder-in-{}", key.as_deref().unwrap_or("none"));
        let row = tree_row(id, depth, sign, name, "", true);
        let row = if group == dialog.group {
            picked(row)
        } else {
            row
        };
        rows = rows.child(row.on_click(cx.listener(move |this, _, _, cx| {
            this.open_menu = None;
            if let Some(dialog) = this.add_folder.dialog.as_mut() {
                dialog.group = group.clone();
            }
            cx.notify();
        })));
    }
    below(tree_menu(shell, "folder-group-menu", rows), false)
}

fn folder_fields(folder: &Folder) -> Div {
    let note = match &folder.known {
        Some(name) => Some(trf("ui.folder.known", &[("name", name.clone())])),
        None => (!folder.git).then(|| tr("ui.project.repo_not_git")),
    };
    let note = note.map(|text| {
        div()
            .flex()
            .items_center()
            .gap_1()
            .text_size(theme::text_meta())
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .child(icon(AppIcon::CircleAlert, 12.))
            .child(div().min_w_0().child(text))
    });
    let path = div()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .truncate()
        .child(folder.path.display().to_string());
    labelled(
        tr("ui.project.name"),
        None,
        Input::new(&folder.name).aria_label(tr("ui.project.name")),
        Vec::new(),
    )
    .children(folder.error.clone().map(field_error))
    .child(path)
    .children(note)
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.add_folder.dialog.as_ref()?;
    let close = dialog_close("folder-x", !dialog.busy);
    let close = close.on_click(cx.listener(|this, _, _, cx| {
        self::close(this);
        cx.notify();
    }));
    let count = dialog.folders.len();
    let go = button("folder-add", trn("ui.folder.add", count), BtnKind::Primary);
    let go = if dialog.busy {
        disabled(go)
    } else {
        go.on_click(cx.listener(|this, _, window, cx| add(this, window, cx)))
    };
    let cancel = button("folder-cancel", tr("ui.common.cancel"), BtnKind::Secondary);
    let cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
        self::close(this);
        cx.notify();
    }));
    let options = (count == 1).then(|| {
        button("folder-more", tr("ui.folder.more"), BtnKind::Ghost)
            .on_click(cx.listener(|this, _, window, cx| more(this, window, cx)))
    });
    let folders = div()
        .id("folder-list")
        .flex()
        .flex_col()
        .gap_4()
        .max_h(px(360.))
        .overflow_y_scroll()
        .children(dialog.folders.iter().map(|f| folder_fields(f).flex_none()));
    let panel = modal_panel(520.)
        .child(dialog_title(trn("ui.folder.title", count), close))
        .child(folders)
        .child(group_field(shell, dialog, cx))
        .child(muted(tr("ui.folder.stays")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().flex().children(options))
                .child(cancel)
                .child(go),
        );
    Some(modal("folder-scrim", panel))
}

/// `--screen drop-…`: the folder the app was started in, held over the window or dropped on it,
/// as the system tells it. `drop-many` drops the folders found in it.
pub fn demo(name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let here = std::env::current_dir().unwrap_or_default();
    let paths: Vec<PathBuf> = match name {
        "drop-many" => ["docs", "src"].map(|dir| here.join(dir)).into(),
        "drop-file" => vec![here.join("README.md")],
        _ => vec![here],
    };
    let dropped = !name.ends_with("-over");
    let position = point(px(500.), px(330.));
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor()
            .timer(std::time::Duration::from_secs(2))
            .await;
        let paths = ExternalPaths(paths.into_iter().collect());
        let mut events = vec![
            FileDropEvent::Entered { position, paths },
            FileDropEvent::Pending { position },
        ];
        if dropped {
            events.push(FileDropEvent::Submit { position });
        }
        for event in events {
            let _ = cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            });
        }
    })
    .detach();
}
