//! The "Git" section: one card per branch of the task. Where its work is (not committed, on this
//! computer, on the server), and the next step to take.

use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::git_actions::{self, Conflict, Form, Solver};
use super::open_tab;
use crate::app::Shell;
use crate::screens::board::mono_label;
use honeypot_client::{ChangedFile, PlaceCommit, PlaceFileChange};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::branches::{self, Branch, Repo, Step};
use honeypot_view::explorer::change_label;
use honeypot_view::tabs::Tab;
use honeypot_view::thread as model;

/// Files drawn in a card; a branch may have thousands.
const SHOWN_FILES: usize = 200;

/// Inside a card.
const SIDE: f32 = 12.;

pub(super) fn git(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mut list = div()
        .id("git-section")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap_3()
        .px(px(10.))
        .pb_3();
    let places = &shell.thread.places;
    let Some(note) = branches::note(places, git_actions::conflict_count(shell)) else {
        return list.children(
            shell
                .thread
                .places_read
                .then(|| muted(tr("ui.thread.git.none")).px(px(8.)).py_1()),
        );
    };
    list = list.child(
        div()
            .flex_none()
            .px(px(4.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(note.text),
    );
    for repo in branches::repos(places) {
        list = list.child(mono_label(repo.name.clone()).flex_none().px(px(4.)).pt_1());
        for branch in &repo.open {
            list = list.child(branch_card(shell, branch, cx));
        }
        list = list.children(merged(shell, &repo, cx));
    }
    list
}

fn id(name: &str, branch: &Branch) -> SharedString {
    format!("git-{name}-{}", branch.place.id).into()
}

fn branch_card(shell: &Shell, branch: &Branch, cx: &mut Context<Shell>) -> Div {
    let work = shell.thread.git();
    let place = &branch.place.id;
    let form = work.form.as_ref().filter(|form| form.place == *place);
    let conflict = work.conflict(branch);
    let error = branch.git.error.clone().map(|error| {
        div()
            .px(px(SIDE))
            .py_2()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::DANGER))
            .child(error)
    });
    let mut view = card()
        .flex_none()
        .overflow_hidden()
        .child(card_head(shell, branch, cx))
        .child(cells(branch))
        .children(error)
        .children(conflict.map(|conflict| conflict_panel(shell, branch, &conflict, cx)));
    if let Some(form) = form {
        view = view.child(form_view(branch, form, cx));
    } else if !branch.steps.is_empty() {
        // With a conflict, the panel has the button to notice.
        let noticed = work.conflict(branch).is_none();
        let mut steps = div().flex().gap_1p5().p(px(SIDE));
        for (ix, step) in branch.steps.iter().enumerate() {
            steps = steps.child(step_button(branch, *step, ix == 0 && noticed, cx));
        }
        view = view.child(steps);
    }
    view.children(details(shell, branch, cx))
}

fn card_head(shell: &Shell, branch: &Branch, cx: &mut Context<Shell>) -> Div {
    let name = branch
        .git
        .branch
        .clone()
        .map_or_else(|| tr("ui.thread.git.detached"), SharedString::from);
    let agents = branch.git.agents.iter().enumerate().map(|(ix, agent)| {
        let title = model::agent_title(&shell.thread.runs, agent);
        let tab = Tab::Agent(agent.clone());
        square_button(
            SharedString::from(format!("git-agent-{}-{ix}", branch.place.id)),
            AppIcon::Agent,
            vec![trf(
                "ui.thread.git.open_agent",
                &[("name", title.to_string())],
            )],
            SquareKind::Ghost,
        )
        .size(px(32.))
        .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx)))
    });
    let agents: Vec<_> = agents.collect();
    div()
        .flex()
        .items_center()
        .gap_1()
        .pl(px(SIDE))
        .pr(px(6.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(branch.title.clone()),
                )
                .child(
                    with_tooltip(div().id(id("name", branch)), name.clone())
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(icon(AppIcon::Branch, ICON_SMALL))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(theme::MONO)
                                .text_size(px(theme::TEXT_META))
                                .child(name),
                        ),
                ),
        )
        .children(agents)
}

/// Where the work is, from this folder to the server.
fn cells(branch: &Branch) -> Div {
    let main = branches::main_name(branch.git).to_owned();
    let mut row = div()
        .flex()
        .border_t_1()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(cell(
            id("files", branch),
            branch.files,
            "ui.thread.git.cell.files",
            tr("ui.thread.git.cell.files_tip"),
            (theme::YOUR_TURN_BG, theme::LINK),
        ))
        .child(cell(
            id("here", branch),
            branch.here,
            "ui.thread.git.cell.here",
            tr("ui.thread.git.cell.here_tip"),
            (theme::RUNNING_BG, theme::RUNNING_TEXT),
        ));
    // On the main branch, what is on the server is done.
    if !branch.on_main {
        row = row.child(cell(
            id("server", branch),
            branch.server,
            "ui.thread.git.cell.server",
            trf("ui.thread.git.cell.server_tip", &[("main", main)]),
            (theme::SUCCESS_BG, theme::SUCCESS_TEXT),
        ));
    }
    row
}

fn cell(
    id: SharedString,
    count: u32,
    label: &str,
    tip: SharedString,
    (bg, fg): (u32, u32),
) -> Stateful<Div> {
    let number = div().text_size(px(16.)).child(count.to_string());
    let view = with_tooltip(div().id(id), tip)
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .items_center()
        .py(px(6.));
    let label = div().text_size(px(theme::TEXT_META)).child(tr(label));
    if count == 0 {
        view.text_color(c(theme::TEXT_SUBTLE))
            .child(number)
            .child(label)
    } else {
        view.bg(c(bg))
            .text_color(c(fg))
            .child(number.font_weight(FontWeight::SEMIBOLD))
            .child(label)
    }
}

/// `first`: the button to notice.
fn step_button(branch: &Branch, step: Step, first: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let label = tr(match step {
        Step::Commit => "ui.thread.git.step.commit",
        Step::Push => "ui.thread.git.step.push",
        Step::Merge => "ui.thread.git.step.merge",
    });
    let kind = if first {
        BtnKind::Primary
    } else {
        BtnKind::Secondary
    };
    let place = branch.place.id.clone();
    tall(button(id(&format!("{step:?}"), branch), label, kind))
        .flex_1()
        .min_w_0()
        .px_2()
        .justify_center()
        .on_click(cx.listener(move |this, _, window, cx| {
            git_actions::ask(this, &place, step, window, cx);
        }))
}

fn form_view(branch: &Branch, form: &Form, cx: &mut Context<Shell>) -> Div {
    let (title, why) = branch.question(form.step);
    let step = form.step;
    let place = form.place.clone();
    let mut go = tall(button("git-go", branch.step_label(step), BtnKind::Primary))
        .w_full()
        .justify_center();
    if form.can_run(cx) {
        go = go.on_click(cx.listener(|this, _, window, cx| git_actions::run(this, window, cx)));
    } else {
        go = disabled(go);
    }
    let mut cancel = tall(button(
        "git-cancel",
        tr("ui.project.cancel"),
        BtnKind::Secondary,
    ))
    .w_full()
    .justify_center();
    if form.busy {
        cancel = disabled(cancel);
    } else {
        cancel = cancel.on_click(cx.listener(move |this, _, window, cx| {
            git_actions::ask(this, &place, step, window, cx);
        }));
    }
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p(px(SIDE))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(muted(why))
        .children(
            form.message
                .as_ref()
                .map(|input| Input::new(input).disabled(form.busy)),
        )
        .children(form.error.clone().map(|error| {
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .child(error)
        }))
        .child(if form.busy {
            div()
                .flex()
                .h(px(TALL))
                .items_center()
                .justify_center()
                .child(spinner("git-busy"))
                .into_any_element()
        } else {
            go.into_any_element()
        })
        .child(cancel)
}

fn conflict_panel(
    shell: &Shell,
    branch: &Branch,
    conflict: &Conflict,
    cx: &mut Context<Shell>,
) -> Div {
    let main = [("main", branches::main_name(branch.git).to_owned())];
    let mut files = div()
        .flex()
        .flex_col()
        .gap_0p5()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META));
    for path in conflict.files.iter().take(SHOWN_FILES) {
        files = files.child(div().child(path.clone()));
    }
    let text = |key: &str| {
        div()
            .text_size(px(theme::TEXT_SECONDARY))
            .child(tr(key))
            .into_any_element()
    };
    let end = if conflict.asked {
        text("ui.thread.git.conflict.asked")
    } else if matches!(git_actions::solver(shell, branch.git), Solver::Nobody) {
        text("ui.thread.git.conflict.nobody")
    } else {
        let place = branch.place.id.clone();
        tall(button(
            id("solve", branch),
            tr("ui.thread.git.conflict.ask"),
            BtnKind::Primary,
        ))
        .w_full()
        .px_2()
        .justify_center()
        .on_click(cx.listener(move |this, _, window, cx| {
            git_actions::ask_to_solve(this, &place, window, cx);
        }))
        .into_any_element()
    };
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p(px(SIDE))
        .bg(c(theme::YOUR_TURN_BG))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(trf("ui.thread.git.conflict.title", &main)),
        )
        .child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .child(trf("ui.thread.git.conflict.why", &main)),
        )
        .child(files)
        .children(more(conflict.files.len()))
        .child(end)
}

/// "And 40 more", when the list is cut.
fn more(total: usize) -> Option<Div> {
    let hidden = total.saturating_sub(SHOWN_FILES);
    (hidden > 0).then(|| muted(trn("ui.thread.git.more", hidden)))
}

/// A line that unfolds what is under it.
fn fold(id: SharedString, label: SharedString, open: bool) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_h(px(40.))
            .px(px(SIDE))
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(icon(
        if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        },
        ICON_SMALL,
    ))
    .child(div().flex_1().min_w_0().child(label))
}

fn details(shell: &Shell, branch: &Branch, cx: &mut Context<Shell>) -> Option<Div> {
    let label = branch.details_label()?;
    let open = shell.thread.git().details.contains(&branch.place.id);
    let place = branch.place.id.clone();
    let line = fold(id("details", branch), label.into(), open).on_click(cx.listener(
        move |this, _, _, cx| {
            let details = &mut this.thread.git_mut().details;
            if !details.remove(&place) {
                details.insert(place.clone());
            }
            cx.notify();
        },
    ));
    let mut view = div()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(line);
    if !open {
        return Some(view);
    }
    let title = |key: &str| {
        div()
            .px(px(SIDE))
            .py_1()
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr(key))
    };
    if !branch.git.files.is_empty() {
        view = view.child(title("ui.thread.git.files"));
        for (ix, file) in branch.git.files.iter().take(SHOWN_FILES).enumerate() {
            view = view.child(file_row(shell, branch, ix, file, cx));
        }
        view = view.children(more(branch.git.files.len()).map(|more| more.px(px(SIDE)).py_1()));
    }
    if !branch.git.commits.is_empty() {
        view = view.child(title("ui.thread.git.commits"));
        for (ix, commit) in branch.git.commits.iter().enumerate() {
            view = view.child(commit_row(branch, ix, commit));
        }
    }
    Some(view.child(div().h(px(6.))))
}

fn file_row(
    shell: &Shell,
    branch: &Branch,
    ix: usize,
    file: &ChangedFile,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let tab = Tab::File {
        place: branch.place.id.clone(),
        path: file.path.clone(),
    };
    let selected = *shell.thread.tabs().active() == tab;
    let mut row = focusable(
        div()
            .id(SharedString::from(format!(
                "git-file-{}-{ix}",
                branch.place.id
            )))
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(34.))
            .mx(px(6.))
            .px(px(6.))
            .py_1()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(file.path.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx))),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_META))
            .child(file.path.clone()),
    )
    .child(
        div()
            .flex_none()
            .text_size(px(theme::TEXT_META))
            .text_color(c(if file.change == PlaceFileChange::Conflicted {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            }))
            .child(change_label(file.change)),
    );
    if selected {
        row = row.bg(c(theme::SURFACE_MUTED));
    }
    row
}

fn commit_row(branch: &Branch, ix: usize, commit: &PlaceCommit) -> Stateful<Div> {
    let (place, color) = if commit.pushed {
        ("ui.thread.git.commit_server", theme::SUCCESS_TEXT)
    } else {
        ("ui.thread.git.commit_here", theme::RUNNING_TEXT)
    };
    let who = [commit.short.as_str(), commit.author.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    with_tooltip_lines(
        div().id(SharedString::from(format!(
            "git-commit-{}-{ix}",
            branch.place.id
        ))),
        vec![commit.title.clone().into(), who.into()],
    )
    .flex()
    .items_center()
    .gap_2()
    .min_h(px(32.))
    .px(px(SIDE))
    .py_1()
    .child(
        div()
            .flex_1()
            .min_w_0()
            .line_clamp(2)
            .text_ellipsis()
            .text_size(px(theme::TEXT_SECONDARY))
            .child(commit.title.clone()),
    )
    .child(
        div()
            .flex_none()
            .text_size(px(theme::TEXT_META))
            .text_color(c(color))
            .child(tr(place)),
    )
}

/// The branches with nothing left to do, folded.
fn merged(shell: &Shell, repo: &Repo, cx: &mut Context<Shell>) -> Option<Div> {
    let first = repo.merged.first()?;
    let open = shell.thread.git().merged.contains(&repo.name);
    let main = first.git.as_ref().map_or("main", branches::main_name);
    let count = repo.merged.len();
    // A plural that also names the branch.
    let key = if count == 1 {
        "ui.thread.git.merged.one"
    } else {
        "ui.thread.git.merged.other"
    };
    let label = trf(key, &[("n", count.to_string()), ("main", main.to_owned())]);
    let name = repo.name.clone();
    let line = fold(format!("git-merged-{name}").into(), label, open)
        .rounded(theme::radius_small())
        .on_click(cx.listener(move |this, _, _, cx| {
            let merged = &mut this.thread.git_mut().merged;
            if !merged.remove(&name) {
                merged.insert(name.clone());
            }
            cx.notify();
        }));
    let mut view = div().flex().flex_col().flex_none().child(line);
    if open {
        for place in &repo.merged {
            view = view.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_h(px(30.))
                    .px(px(SIDE))
                    .child(icon_colored(
                        AppIcon::Check,
                        ICON_SMALL,
                        theme::SUCCESS_TEXT,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(place.name.clone()),
                    ),
            );
        }
    }
    Some(view)
}
