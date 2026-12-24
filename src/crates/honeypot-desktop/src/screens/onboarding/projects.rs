//! Step 3 of the guide: the folders where an agent worked already, to add as projects. One can
//! also be picked, or dropped on the window.

use std::collections::BTreeMap;
use std::path::PathBuf;

use gpui_kit::*;
use honeypot_harness::known_folders::{Sources, known_folders};
use jiff::{Span, Timestamp};

use super::steps::frame;
use super::{Step, back, footer, go, heading, is_running, note, onward, quiet, spacer};
use crate::app::Shell;
use crate::harness_check;
use crate::screens::add_folder::{draft, why};
use crate::screens::global_settings::run;
use crate::screens::project_form::field_error;
use honeypot_ui::checkbox::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::honeycomb;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::dropped_folder::same_folder;
use honeypot_view::guide::{self, Folder};
use honeypot_view::namesakes;

#[derive(Default)]
pub(super) struct Found {
    /// `None`: not looked for yet.
    folders: Option<Vec<Folder>>,
    loading: bool,
    /// How many projects there were when their folders were taken out of the list.
    compared: Option<usize>,
    all: bool,
    busy: bool,
    errors: BTreeMap<PathBuf, SharedString>,
}

impl Found {
    /// Sample folders for the mock; `none`: a computer where no agent worked.
    pub fn set_mock(&mut self, none: bool) {
        let samples = [
            ("boutique-web", "claude", 20),
            ("api-paiement", "claude", 45),
            ("site-vitrine", "codex", 24 * 6),
            ("outils-equipe", "claude", 24 * 12),
            ("application-mobile", "codex", 24 * 25),
            ("vieux-projet", "claude", 24 * 80),
            ("essais", "claude", 24 * 140),
            ("documentation", "codex", 24 * 200),
        ];
        let now = Timestamp::now();
        let folders = samples.iter().map(|(name, harness, hours)| {
            let path = PathBuf::from(r"C:\Users\camille\code").join(name);
            let used = now.checked_sub(Span::new().hours(*hours)).ok();
            Folder::found(path, harness_check::label(harness), used, now)
        });
        self.folders = Some(if none { Vec::new() } else { folders.collect() });
        // The projects of the mock are elsewhere.
        self.compared = Some(usize::MAX);
    }
}

/// Can a folder be dropped now?
pub fn takes_folders(shell: &Shell) -> bool {
    shell.startup.step == Step::Projects && !shell.startup.projects.busy
}

/// Folders picked, or dropped on the window. Ignored on the other pages of the guide.
pub fn add_folders(shell: &mut Shell, paths: Vec<PathBuf>, cx: &mut Context<Shell>) {
    if !takes_folders(shell) {
        return;
    }
    let found = &mut shell.startup.projects;
    let folders = found.folders.get_or_insert_default();
    for path in paths {
        guide::add(folders, path, same_folder);
    }
    // A folder that a project has already is taken out again.
    if found.compared != Some(usize::MAX) {
        found.compared = None;
    }
    cx.notify();
}

fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let live = shell.service.is_live();
    let found = &mut shell.startup.projects;
    if found.loading || found.folders.is_some() {
        return;
    }
    if !live {
        found.set_mock(false);
        return;
    }
    found.loading = true;
    let looked = cx.background_executor().spawn(async move {
        let now = Timestamp::now();
        let known = known_folders(&Sources::of_this_machine()).into_iter();
        let folders = known.map(|folder| {
            let used = folder.used.and_then(|at| Timestamp::try_from(at).ok());
            let agent = folder.harness.to_string();
            Folder::found(folder.path, harness_check::label(&agent), used, now)
        });
        folders.collect::<Vec<_>>()
    });
    cx.spawn_in(window, async move |this, cx| {
        let mut looked = looked.await;
        let _ = this.update(cx, |shell, cx| {
            let found = &mut shell.startup.projects;
            found.loading = false;
            // Those dropped while the search ran stay on top.
            let dropped = found.folders.take().unwrap_or_default();
            for folder in dropped.into_iter().rev() {
                guide::add(&mut looked, folder.path, same_folder);
            }
            found.folders = Some(looked);
            found.compared = None;
            cx.notify();
        });
    })
    .detach();
}

/// Takes out the folders that a project has already.
fn compare(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let projects: Vec<_> = shell.store.projects.iter().map(|p| p.id.clone()).collect();
    let found = &mut shell.startup.projects;
    let ready = found.folders.is_some() && !found.busy && found.compared != Some(usize::MAX);
    if !ready || found.compared == Some(projects.len()) || !is_running(shell) {
        return;
    }
    let found = &mut shell.startup.projects;
    found.compared = Some(projects.len());
    if projects.is_empty() {
        return;
    }
    run(
        shell,
        window,
        cx,
        move |client| {
            let configs = projects
                .iter()
                .filter_map(|id| client.project_config(id).ok());
            let repos = configs.flat_map(|file| file.config.repos);
            Ok(repos
                .map(|repo| PathBuf::from(repo.path))
                .collect::<Vec<_>>())
        },
        |shell, used, _, _| {
            let used = used.unwrap_or_default();
            if let Some(folders) = &mut shell.startup.projects.folders {
                folders.retain(|f| !used.iter().any(|path| same_folder(path, &f.path)));
            }
        },
    );
}

fn browse(window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: true,
        prompt: Some(tr("ui.guide.projects.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let _ = this.update(cx, |shell, cx| add_folders(shell, paths, cx));
    })
    .detach();
}

/// One project for each checked folder, then the next page. Those refused stay, with the reason.
fn add(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let (projects, tree) = (&shell.store.projects, &shell.store.tree);
    let found = &mut shell.startup.projects;
    if found.busy {
        return;
    }
    let mut wanted: Vec<(String, PathBuf)> = Vec::new();
    for folder in found.folders.iter().flatten().filter(|f| f.checked) {
        let name = guide::free_name(&folder.name, |name| {
            let twin = |(other, _): &(String, PathBuf)| other.to_lowercase() == name.to_lowercase();
            wanted.iter().any(twin) || namesakes::is_taken(name, None, projects, tree)
        });
        wanted.push((name, folder.path.clone()));
    }
    found.busy = true;
    found.errors.clear();
    cx.notify();
    run(
        shell,
        window,
        cx,
        move |client| {
            let done = wanted.into_iter().map(|(name, path)| {
                let created = client.create_project(None, &draft(name, &path));
                (path, created)
            });
            Ok(done.collect::<Vec<_>>())
        },
        |shell, done, _, cx| {
            let found = &mut shell.startup.projects;
            found.busy = false;
            for (path, created) in done.unwrap_or_default() {
                match why(created) {
                    Ok(_) => {
                        if let Some(folders) = &mut found.folders {
                            folders.retain(|f| f.path != path);
                        }
                    }
                    Err(error) => {
                        found.errors.insert(path, error);
                    }
                }
            }
            let refused = !found.errors.is_empty();
            shell.store.refresh();
            if !refused && shell.startup.step == Step::Projects {
                go(shell, Step::Tastes, cx);
            }
        },
    );
}

// ---------------------------------------------------------------- the page

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    load(shell, window, cx);
    compare(shell, window, cx);
    let has_projects = !shell.store.projects.is_empty();
    let found = &shell.startup.projects;
    let looking = found.loading;
    let empty = !looking && found.folders.as_ref().is_none_or(Vec::is_empty);
    let count = guide::checked(found.folders.as_deref().unwrap_or_default());
    let lead = if empty {
        "ui.guide.projects.lead_none"
    } else {
        "ui.guide.projects.lead"
    };
    let mut content = div().child(heading(tr("ui.guide.projects.title"), tr(lead)));
    if has_projects {
        let already = trn("ui.guide.projects.already", shell.store.projects.len());
        content = content.child(note(AppIcon::Check, already));
    }
    content = if looking {
        content.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(spinner("guide-folders"))
                .child(muted(tr("ui.guide.projects.looking"))),
        )
    } else if empty {
        content.child(drop_zone(cx))
    } else {
        content.child(list(shell, cx)).child(more(cx))
    };
    if !empty {
        content = content.child(note(AppIcon::Private, tr("ui.guide.projects.private")));
    }

    let mut foot = footer().child(back(Step::Root, cx)).child(spacer());
    let later = cx.listener(|shell, _: &ClickEvent, _, cx| go(shell, Step::Tastes, cx));
    if count > 0 {
        if !found.busy {
            let skip = quiet("guide-later", tr("ui.guide.later")).on_click(later);
            foot = foot.child(skip);
        }
        let running = is_running(shell);
        let label = if running {
            trn("ui.guide.projects.add", count)
        } else {
            tr("ui.guide.projects.starting")
        };
        let next = onward(label, BtnKind::Primary);
        foot = foot.child(if found.busy || !running {
            disabled(next)
        } else {
            next.on_click(cx.listener(|shell, _, window, cx| add(shell, window, cx)))
        });
    } else {
        let (label, kind) = if has_projects {
            ("ui.guide.next", BtnKind::Primary)
        } else {
            ("ui.guide.later", BtnKind::Secondary)
        };
        foot = foot.child(onward(tr(label), kind).on_click(later));
    }
    frame(shell, content, foot, window, cx)
}

fn list(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let found = &shell.startup.projects;
    let folders = found.folders.as_deref().unwrap_or_default();
    let shown = guide::shown(folders, found.all);
    let mut rows = card();
    for (place, folder) in folders.iter().take(shown).enumerate() {
        let row = row(folder, found, place, cx);
        rows = rows.child(if place > 0 {
            row.border_t_1().border_color(c(theme::BORDER))
        } else {
            row
        });
    }
    let all = (shown < folders.len()).then(|| {
        div().flex().child(
            button_with_icon(
                "guide-all-folders",
                AppIcon::ChevronDown,
                trn("ui.guide.projects.all", folders.len()),
                BtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.startup.projects.all = true;
                cx.notify();
            })),
        )
    });
    div().flex().flex_col().gap_1().child(rows).children(all)
}

fn row(folder: &Folder, found: &Found, place: usize, cx: &mut Context<Shell>) -> Div {
    let check = checkbox(
        SharedString::from(format!("guide-folder-{place}")),
        folder.name.clone(),
        folder.checked,
    );
    let check = if found.busy {
        disabled(check)
    } else {
        let path = folder.path.clone();
        check.on_click(cx.listener(move |shell, _, _, cx| {
            let found = &mut shell.startup.projects;
            let mut folders = found.folders.iter_mut().flatten();
            if let Some(folder) = folders.find(|f| f.path == path) {
                folder.checked = !folder.checked;
            }
            found.errors.remove(&path);
            cx.notify();
        }))
    };
    div()
        .flex()
        .flex_col()
        .justify_center()
        .min_h(px(58.))
        .px_4()
        .py_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(200.))
                        .overflow_hidden()
                        .font_weight(FontWeight::MEDIUM)
                        .child(check),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(theme::mono())
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(folder.path.display().to_string()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(folder.used.clone()),
                ),
        )
        .children(found.errors.get(&folder.path).cloned().map(field_error))
}

fn pick_button(label: &'static str, cx: &mut Context<Shell>) -> Stateful<Div> {
    button_with_icon(
        "guide-pick-folder",
        AppIcon::FolderAdd,
        tr(label),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|_, _, window, cx| browse(window, cx)))
}

fn more(cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(pick_button("ui.guide.projects.other", cx))
        .child(muted(tr("ui.guide.projects.or_drop")))
}

fn drop_zone(cx: &mut Context<Shell>) -> Div {
    let folder = honeycomb::cell(42.)
        .child(honeycomb::shape(honeycomb::honey(), None))
        .child(icon_colored(AppIcon::FolderAdd, 28., theme::ON_ACCENT));
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .min_h(px(280.))
        .p_6()
        .rounded(theme::radius_section())
        .bg(c(theme::HONEY_DROP))
        .border_2()
        .border_dashed()
        .border_color(c(theme::HONEY_EDGE))
        .child(folder)
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.guide.projects.drop")),
        )
        .child(pick_button("ui.guide.projects.pick", cx))
}
