//! The "Git" section: the branches of the task, and in each one the work that waits: the files to
//! commit, the commits to push, the commits to merge. Each list has the button that moves it.

use gpui_kit::component::input::Input;
use gpui_kit::*;

use super::git_actions::{self, Conflict, Form, Solver};
use super::git_pulls;
use super::open_tab;
use crate::app::Shell;
use crate::dictation;
use crate::screens::board::mono_label;
use crate::screens::{cut_notice, machine_notice};
use honeypot_client::{ChangedFile, PlaceCommit, PlaceFileChange};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::branches::{self, Branch, Pile, Repo, Step};
use honeypot_view::delivery;
use honeypot_view::explorer::{change_label, split};
use honeypot_view::tabs::Tab;
use honeypot_view::thread as model;

/// Files drawn in a list; a branch may have thousands.
const SHOWN_FILES: usize = 200;

/// Lines of a list before "show the others": the next list stays in sight.
const SHORT: usize = 8;

/// The left of the texts, the same as the headings of the sections.
const SIDE: f32 = 14.;

pub(super) fn git(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mut list = div()
        .id("git-section")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .pb_3();
    list = list.children(git_pulls::section(shell, cx));
    let repos = branches::repos(&shell.thread.places);
    if repos.is_empty() {
        return list.children(
            shell
                .thread
                .places_read
                .then(|| muted(tr("ui.thread.git.none")).px(px(SIDE)).py_1()),
        );
    }
    if let Some(read) = machine_notice::read_at(shell) {
        list = list.child(read.px(px(SIDE)).py_1());
    }
    let open: Vec<&Branch> = repos.iter().flat_map(|repo| &repo.open).collect();
    let alone = open.len() == 1;
    // One branch opens by itself: the one in conflict, else the first with something to do.
    let first = open
        .iter()
        .find(|branch| shell.thread.git().conflict(branch).is_some())
        .or_else(|| open.iter().find(|branch| !branch.steps.is_empty()))
        .or(open.first())
        .map(|branch| branch.place.id.clone());
    if open.is_empty() && repos.iter().any(|repo| !repo.merged.is_empty()) {
        list = list.child(
            muted(tr("ui.thread.git.note.all_merged"))
                .px(px(SIDE))
                .py_1(),
        );
    }
    for repo in &repos {
        if repos.len() > 1 {
            list = list.child(
                mono_label(repo.name.clone())
                    .flex_none()
                    .px(px(SIDE))
                    .pt_3()
                    .pb_1(),
            );
        }
        for branch in &repo.open {
            let place = &branch.place.id;
            let work = shell.thread.git();
            let asked = work.form.as_ref().is_some_and(|form| form.place == *place);
            let wanted = work.unfolded.get(place).copied();
            let open = alone || asked || wanted.unwrap_or(first.as_ref() == Some(place));
            list = list.child(branch_view(shell, branch, alone, open, cx));
        }
        list = list.children(merged(shell, repo, cx));
        list = list.children(repo.clean.iter().map(clean));
    }
    list
}

/// The folder of the project, when nothing waits there: where its commits are.
fn clean(branch: &Branch) -> Stateful<Div> {
    let words = (branch.server_words()).unwrap_or_else(|| tr("ui.thread.git.empty").to_string());
    with_tooltip_lines(
        div().id(id("clean", branch)),
        vec![
            branch.subtitle.clone().into(),
            branch.place.path.clone().into(),
        ],
    )
    .flex()
    .flex_none()
    .items_center()
    .gap_2()
    .min_h(px(36.))
    .px(px(SIDE))
    .child(icon_colored(
        AppIcon::Branch,
        ICON_SMALL,
        theme::TEXT_SUBTLE,
    ))
    .child(div().flex_none().child(branch.title.clone()))
    .child(
        div()
            .min_w_0()
            .truncate()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(words),
    )
}

fn id(name: &str, branch: &Branch) -> SharedString {
    format!("git-{name}-{}", branch.place.id).into()
}

/// `alone`: the only branch of the section, which does not fold.
fn branch_view(
    shell: &Shell,
    branch: &Branch,
    alone: bool,
    open: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let view = div()
        .flex()
        .flex_col()
        .flex_none()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(branch_head(shell, branch, alone, open, cx));
    let body = open.then(|| branch_body(shell, branch, cx));
    view.child((shell.veils).unfolding(id("unfolds", branch), theme::SURFACE_SOFT, body))
}

fn branch_body(shell: &Shell, branch: &Branch, cx: &mut Context<Shell>) -> Div {
    let conflict = shell.thread.git().conflict(branch);
    let error = branch.git.error.clone().map(|error| {
        div()
            .px(px(SIDE))
            .pb_2()
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(error)
    });
    // With a conflict, the panel has the button to notice.
    let noticed = conflict.is_none();
    let piles = branch.piles();
    let empty = piles.is_empty() && error.is_none();
    let server = branch.server_words().filter(|_| !empty);
    let mut view = div()
        .flex()
        .flex_col()
        .children(error)
        .children(conflict.map(|conflict| conflict_panel(shell, branch, &conflict, cx)))
        .children(empty.then(|| muted(tr("ui.thread.git.empty")).px(px(SIDE)).pb_2()))
        .children(server.map(|words| muted(words).px(px(SIDE)).pb_1()));
    for pile in &piles {
        let first = noticed && branch.steps.first() == Some(&pile.step);
        view = view.child(pile_view(shell, branch, pile, first, cx));
    }
    view.children(proposal_view(shell, branch, cx))
}

/// The other way out of the branch: a pull request, which sends it by itself.
fn proposal_view(shell: &Shell, branch: &Branch, cx: &mut Context<Shell>) -> Option<Div> {
    let line = delivery::line_of(branch.place, branch.git);
    let form = (shell.thread.git().form.as_ref())
        .filter(|form| form.place == line.place && form.step == Step::PullRequest)
        .filter(|form| !form.beside_report());
    let buttons = super::report_delivery::pull_request_buttons(shell, &line, false, cx);
    if form.is_none() && buttons.is_empty() {
        return None;
    }
    Some(match form {
        Some(form) => branch_form(branch, form, cx),
        None => div().flex().gap_2().px(px(SIDE)).pb_3().children(buttons),
    })
}

fn branch_head(
    shell: &Shell,
    branch: &Branch,
    alone: bool,
    open: bool,
    cx: &mut Context<Shell>,
) -> Div {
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
    let conflict = shell.thread.git().conflict(branch).is_some();
    let under = div().text_size(theme::text_meta());
    let under = if open {
        under
            .text_color(c(theme::TEXT_SUBTLE))
            .truncate()
            .child(branch.subtitle.clone())
    } else if conflict {
        under
            .text_color(c(theme::DANGER))
            .child(trn("ui.thread.git.note.conflicts", 1))
    } else {
        under
            .text_color(c(theme::TEXT_SUBTLE))
            .child(branch.summary())
    };
    let sign = if alone {
        AppIcon::Branch
    } else if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let mut name = with_tooltip_lines(
        div().id(id("name", branch)),
        vec![
            branch.title.clone().into(),
            branch.subtitle.clone().into(),
            branch.place.path.clone().into(),
        ],
    )
    .flex()
    .flex_1()
    .min_w_0()
    .items_start()
    .gap_2()
    .pl(px(SIDE))
    .py(px(9.))
    .child(
        div()
            .flex_none()
            .pt(px(5.))
            .child(icon_colored(sign, ICON_SMALL, theme::TEXT_SUBTLE)),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(branch.title.clone()),
            )
            .child(under),
    );
    if !alone {
        let place = branch.place.id.clone();
        name = focusable(name)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(branch.title.clone())
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                let unfolded = &mut this.thread.git_mut().unfolded;
                unfolded.insert(place.clone(), !open);
                cx.notify();
            }));
    }
    div()
        .flex()
        .items_center()
        .pr(px(8.))
        .child(name)
        .children(agents)
}

/// A list of files or commits, under its name, its size and its button.
fn pile_view(
    shell: &Shell,
    branch: &Branch,
    pile: &Pile,
    first: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let step = pile.step;
    let work = shell.thread.git();
    let form = work
        .form
        .as_ref()
        .filter(|form| form.place == branch.place.id && form.step == step)
        .filter(|form| !form.beside_report());
    let title = tr(match step {
        Step::Commit => "ui.thread.git.pile.files",
        Step::Push => "ui.thread.git.pile.push",
        Step::Merge | Step::PullRequest => "ui.thread.git.pile.merge",
    });
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(40.))
        .pl(px(SIDE))
        .pr(px(SIDE))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(theme::text_secondary())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .flex_1()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(pile.count.to_string()),
        )
        .children(
            (pile.ready && form.is_none()).then(|| step_button(shell, branch, step, first, cx)),
        );

    let key = id(&format!("list-{step:?}"), branch);
    let whole = work.whole.contains(key.as_ref());
    let limit = if whole { SHOWN_FILES } else { SHORT };
    let rows: Vec<AnyElement> = if step == Step::Commit {
        let files = branch.git.files.iter().take(limit).enumerate();
        files
            .map(|(ix, file)| file_row(shell, &branch.place.id, ix, file, cx).into_any_element())
            .collect()
    } else {
        let commits = branch.commits(step).into_iter().take(limit);
        commits
            .map(|commit| commit_row(branch, commit).into_any_element())
            .collect()
    };
    let hidden = (pile.count as usize).saturating_sub(rows.len());
    let end = (hidden > 0).then(|| {
        if whole {
            // Not known here: git and this list both have a limit.
            return muted(trn("ui.thread.git.more", hidden))
                .px(px(SIDE))
                .py_1()
                .into_any_element();
        }
        let label = trn("ui.thread.git.show_more", hidden);
        focusable(div().id(id(&format!("more-{step:?}"), branch)))
            .flex()
            .items_center()
            .h(px(30.))
            .mx(px(6.))
            .px(px(SIDE - 6.))
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.thread.git_mut().whole.insert(key.to_string());
                cx.notify();
            }))
            .child(label)
            .into_any_element()
    });
    div()
        .flex()
        .flex_col()
        .pb_1p5()
        .child(head)
        .children(form.map(|form| branch_form(branch, form, cx)))
        .children(rows)
        .children(end)
}

/// `first`: the button to notice.
fn step_button(
    shell: &Shell,
    branch: &Branch,
    step: Step,
    first: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let label = tr(match step {
        Step::Commit => "ui.thread.git.step.commit",
        Step::Push => "ui.thread.git.step.push",
        Step::Merge => "ui.thread.git.step.merge",
        Step::PullRequest => "ui.delivery.pr.make",
    });
    let kind = if first {
        BtnKind::Primary
    } else {
        BtnKind::Secondary
    };
    let place = branch.place.id.clone();
    let button = button(id(&format!("{step:?}"), branch), label, kind)
        .h(px(28.))
        .px(px(10.));
    if cut_notice::open_is_quiet(shell) {
        return disabled(button);
    }
    button.on_click(cx.listener(move |this, _, window, cx| {
        git_actions::ask(this, &place, step, window, cx);
    }))
}

fn branch_form(branch: &Branch, form: &Form, cx: &mut Context<Shell>) -> Div {
    let (title, why) = branch.question(form.step);
    // The button of a commit already says how many files.
    let title = (form.step != Step::Commit).then_some(title);
    let view = form_view(title, why, branch.step_label(form.step), form, cx);
    view.mx(px(10.)).mb_2()
}

/// The question of a step, its message, and its two buttons.
pub(super) fn form_view(
    title: Option<String>,
    why: String,
    label: String,
    form: &Form,
    cx: &mut Context<Shell>,
) -> Div {
    let mut go = button("git-go", label, BtnKind::Primary).flex_1().min_w_0();
    if form.can_run(cx) {
        go = go.on_click(cx.listener(|this, _, window, cx| git_actions::run(this, window, cx)));
    } else {
        go = disabled(go);
    }
    let mut cancel = button("git-cancel", tr("ui.project.cancel"), BtnKind::Secondary);
    if form.busy {
        cancel = disabled(cancel);
    } else {
        cancel = cancel.on_click(cx.listener(|this, _, _, cx| {
            this.thread.git_mut().form = None;
            cx.notify();
        }));
    }
    let go = if form.busy {
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .child(spinner("git-busy"))
            .into_any_element()
    } else {
        go.into_any_element()
    };
    card()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .p(px(12.))
        .children(title.map(|title| div().font_weight(FontWeight::SEMIBOLD).child(title)))
        .child(muted(why))
        .children(
            form.message
                .as_ref()
                .map(|input| dictation::beside(input, Input::new(input).disabled(form.busy), cx)),
        )
        .children(form.error.clone().map(|error| {
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::DANGER))
                .child(error)
        }))
        .child(div().flex().justify_end().gap_2().child(cancel).child(go))
}

/// The name first, then its folder: the names are what the eye looks for.
pub(super) fn file_row(
    shell: &Shell,
    place: &str,
    ix: usize,
    file: &ChangedFile,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let tab = Tab::File {
        place: place.to_owned(),
        path: file.path.clone(),
    };
    let selected = *shell.thread.tabs().active() == tab;
    let (folder, name) = split(&file.path);
    let mut label = div().flex_none().max_w(relative(0.65)).truncate();
    if file.change == PlaceFileChange::Deleted {
        label = label.line_through();
    }
    let counted = |sign: &str, count: u32, color: theme::Color| {
        (count > 0).then(|| div().text_color(c(color)).child(format!("{sign}{count}")))
    };
    let end = div()
        .flex()
        .flex_none()
        .gap_1()
        .text_size(theme::text_meta());
    let end = match file.change {
        PlaceFileChange::Modified if file.added + file.removed > 0 => end
            .children(counted("+", file.added, theme::SUCCESS_TEXT))
            .children(counted("-", file.removed, theme::DANGER)),
        PlaceFileChange::Conflicted => end
            .text_color(c(theme::DANGER))
            .child(change_label(file.change)),
        _ => end
            .text_color(c(theme::TEXT_SUBTLE))
            .child(change_label(file.change)),
    };
    let row = focusable(with_tooltip(
        div().id(SharedString::from(format!("git-file-{place}-{ix}"))),
        file.path.clone().into(),
    ))
    .flex()
    .items_center()
    .gap_2()
    .h(px(30.))
    .mx(px(6.))
    .px(px(SIDE - 6.))
    .rounded(theme::radius_small())
    .cursor_pointer()
    .role(Role::Button)
    .aria_label(file.path.clone())
    .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx)))
    .child(label.child(name.to_owned()))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            // The end of a path says more than its start.
            .text_ellipsis_start()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(folder.to_owned()),
    )
    .child(end);
    if selected {
        row.bg(c(theme::SURFACE_MUTED))
    } else {
        row
    }
}

fn commit_row(branch: &Branch, commit: &PlaceCommit) -> Stateful<Div> {
    let who = [commit.short.as_str(), commit.author.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    with_tooltip_lines(
        div().id(id(&format!("commit-{}", commit.short), branch)),
        vec![commit.title.clone().into(), who.into()],
    )
    .flex()
    .items_center()
    .gap_2()
    .h(px(28.))
    .px(px(SIDE))
    .child(
        div()
            .flex_none()
            .size(px(5.))
            .rounded_full()
            .bg(c(theme::TEXT_SUBTLE)),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(theme::text_secondary())
            .child(commit.title.clone()),
    )
}

pub(super) fn conflict_panel(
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
        .font_family(theme::mono())
        .text_size(theme::text_meta());
    for path in conflict.files.iter().take(SHOWN_FILES) {
        files = files.child(div().child(path.clone()));
    }
    let text = |key: &str| {
        div()
            .text_size(theme::text_secondary())
            .child(tr(key))
            .into_any_element()
    };
    let end = if conflict.asked {
        text("ui.thread.git.conflict.asked")
    } else if matches!(git_actions::solver(shell, branch.git), Solver::Nobody) {
        text("ui.thread.git.conflict.nobody")
    } else {
        let place = branch.place.id.clone();
        let ask = tall(button(
            id("solve", branch),
            tr("ui.thread.git.conflict.ask"),
            BtnKind::Primary,
        ))
        .w_full()
        .px_2()
        .justify_center();
        let ask = if cut_notice::open_is_quiet(shell) {
            disabled(ask)
        } else {
            ask.on_click(cx.listener(move |this, _, window, cx| {
                git_actions::ask_to_solve(this, &place, window, cx);
            }))
        };
        ask.into_any_element()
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
                .text_size(theme::text_secondary())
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
            .text_size(theme::text_secondary())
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
    let rows = open.then(|| {
        let mut rows = div().flex().flex_col();
        for place in &repo.merged {
            rows = rows.child(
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
        rows
    });
    let unfolds = SharedString::from(format!("git-unfolds-{}", repo.name));
    let rows = (shell.veils).unfolding(unfolds, theme::SURFACE_SOFT, rows);
    Some(div().flex().flex_col().flex_none().child(line).child(rows))
}
