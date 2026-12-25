//! Before a launch on another machine: what is ready there, the commit the agent starts from, the
//! commits only this computer has, and what stays here. The words and the rules are in
//! [`honeypot_view::code_start`].

use std::sync::Arc;

use honeypot_core::code::CodeQuestion;
use honeypot_ui::checkbox::checkbox;
use honeypot_view::code_start::{From, Plan, RepoPlan, Said, Seen, Tone};
use honeypot_view::machines;
use jiff::Timestamp;

use super::*;
use crate::screens::description;

/// What is under a line stands under its text.
const INDENT: f32 = ICON_SMALL + 10.;
/// The columns of the table of the repositories.
const COLUMNS: [f32; 3] = [0.22, 0.36, 0.42];

/// `None` for a launch on this computer.
pub(super) fn before(
    shell: &Shell,
    subject: &Subject,
    preview: &LaunchPreview,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let away = shell.store.machine(subject.machine.as_ref()?)?;
    let name = away.name().to_owned();
    let asked = &subject.question;
    let projects = asked.projects.iter().map(|id| away.side.project_name(id));
    let projects: Vec<String> = projects.collect();
    let places = machines::places(&away.side.counters);
    let ready = code_start::ready_line(&projects, &asked.orchestration, places);
    let title = trf("ui.machines.before.title", &[("name", name.clone())]);
    let view = div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(marked(AppIcon::Check, theme::SUCCESS, div().child(ready)));
    Some(
        match (start::seen(shell, subject), subject.code_question()) {
            (Some(Seen::Asking), _) => view.child(marked(
                AppIcon::Branch,
                theme::TEXT_SUBTLE,
                muted(tr("ui.machines.code.asking")),
            )),
            (Some(Seen::Failed(error)), Some(question)) => {
                let line = Said {
                    text: trf("ui.machines.code.failed", &[("name", name)]).to_string(),
                    detail: error.to_string(),
                };
                view.child(problem(shell, subject, line, question, cx))
            }
            (Some(Seen::Known(plan)), Some(question)) => {
                known(shell, subject, view, &name, &plan, question, cx)
            }
            _ => copy_there(view, &name, preview),
        },
    )
}

/// Its service does not say more, or the run works in the folder of the human there.
fn copy_there(view: Div, name: &str, preview: &LaunchPreview) -> Div {
    let starts = machines::start_lines(name, &preview.repos).into_iter();
    let stays = Said {
        text: tr("ui.machines.before.stays").to_string(),
        detail: trf(
            "ui.machines.before.stays_help",
            &[("name", name.to_owned())],
        )
        .to_string(),
    };
    view.children(starts.map(|text| marked(AppIcon::Branch, theme::TEXT_SUBTLE, div().child(text))))
        .child(said(AppIcon::FileRead, theme::TEXT_SUBTLE, stays))
}

fn known(
    shell: &Shell,
    subject: &Subject,
    mut view: Div,
    name: &str,
    plan: &Plan,
    question: CodeQuestion,
    cx: &mut Context<Shell>,
) -> Div {
    let now = Timestamp::now();
    match plan.repos.as_slice() {
        [] => {}
        // What git refused is said just after.
        [only] if only.refusal().is_some() => {}
        [only] => {
            let detail = code_start::start_detail(only, name, plan.sends(), now);
            view = view.child(one_repo(shell, subject, only, detail, cx));
        }
        repos => {
            let n = repos.len().to_string();
            let text = trf("ui.machines.code.starts_repos", &[("n", n)]);
            let content = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(text)
                .child(table(shell, subject, plan, name, now, cx));
            view = view.child(marked(AppIcon::Branch, theme::TEXT_SUBTLE, content));
        }
    }
    if let Some(refusal) = code_start::refusal(plan, name) {
        view = view
            .child(problem(shell, subject, refusal, question, cx))
            .child(as_is(subject, plan, now, cx));
    }
    let alone = plan.repos.len() == 1;
    for repo in &plan.repos {
        let stuck = repo.own.as_ref().is_some_and(|own| own.push.is_none());
        // The table already counts them; what cannot be sent needs a word.
        if let Some(own) = code_start::own_line(repo, name).filter(|_| alone || stuck) {
            view = view
                .child(said(AppIcon::CircleAlert, theme::ACCENT_TEXT_ON_SOFT, own))
                .children(alone.then(|| commits(repo)));
        }
    }
    if let Some((send, without)) = code_start::ways(plan, name) {
        let sends = plan.sends();
        let ways = div()
            .flex()
            .gap_3()
            .pl(px(INDENT))
            .child(way(subject, "send", send, sends, true, cx))
            .child(way(subject, "without", without, !sends, false, cx));
        view = view.child(ways);
    }
    let changed = code_start::changed_line(plan);
    view.children(changed.map(|line| said(AppIcon::FileRead, theme::TEXT_SUBTLE, line)))
}

/// An icon, then what it marks.
fn marked(mark: AppIcon, color: theme::Color, content: Div) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(INDENT - ICON_SMALL))
        .child(
            div()
                .flex_none()
                .pt(px(3.))
                .child(icon_colored(mark, ICON_SMALL, color)),
        )
        .child(content.flex_1().min_w_0())
}

fn words(line: Said, strong: bool) -> Div {
    let text = div().child(line.text);
    let text = if strong {
        text.font_weight(FontWeight::SEMIBOLD)
    } else {
        text
    };
    let detail = (!line.detail.is_empty()).then(|| muted(line.detail));
    div().flex().flex_col().child(text).children(detail)
}

fn said(mark: AppIcon, color: theme::Color, line: Said) -> Div {
    marked(mark, color, words(line, false))
}

/// The branch of the only repository, and which commit that is.
fn one_repo(
    shell: &Shell,
    subject: &Subject,
    repo: &RepoPlan,
    detail: String,
    cx: &mut Context<Shell>,
) -> Div {
    if matches!(repo.from, From::OldCopy { .. }) {
        let line = Said {
            text: tr("ui.machines.code.starts_copy").to_string(),
            detail,
        };
        return said(AppIcon::Branch, theme::TEXT_SUBTLE, line);
    }
    let row = div()
        .flex()
        .items_center()
        .gap_3()
        .child(div().flex_none().child(tr("ui.machines.code.starts")))
        .child(
            div()
                .w(px(260.))
                .min_w_0()
                .child(branch_menu::picker(shell, subject, 0, repo, cx)),
        );
    let width = match subject.place {
        Place::NewTask => 748.,
        _ => 460.,
    };
    // Under the commit it starts from, which stays in view.
    let menu = branch_menu::menu(shell, subject, 0, repo, 30., width, cx);
    let content = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(row)
        .child(muted(detail))
        .children(menu);
    div()
        .flex()
        .items_start()
        .gap(px(INDENT - ICON_SMALL))
        .child(div().flex_none().pt(px(11.)).child(icon_colored(
            AppIcon::Branch,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )))
        .child(content)
}

fn cells(cells: [Div; 3]) -> Div {
    let cells = cells.into_iter().zip(COLUMNS);
    div()
        .flex()
        .items_center()
        .children(cells.map(|(cell, share)| cell.w(relative(share)).min_w_0().pr_3()))
}

fn table(
    shell: &Shell,
    subject: &Subject,
    plan: &Plan,
    name: &str,
    now: Timestamp,
    cx: &mut Context<Shell>,
) -> Div {
    let code = trf("ui.machines.code.column.code", &[("name", name.to_owned())]);
    let head = cells([
        div().child(tr("ui.machines.code.column.repo")),
        div().child(tr("ui.machines.code.column.branch")),
        div().child(code),
    ])
    .py_2()
    .text_size(theme::text_meta())
    .font_weight(FontWeight::SEMIBOLD)
    .text_color(c(theme::TEXT_SUBTLE));
    let mut table = div().flex().flex_col().child(head);
    for (ix, repo) in plan.repos.iter().enumerate() {
        let from = match repo.from {
            From::OldCopy { .. } => muted(tr("ui.machines.code.copy_there")),
            _ => div()
                .relative()
                .child(branch_menu::picker(shell, subject, ix, repo, cx))
                .children(branch_menu::menu(shell, subject, ix, repo, 6., 460., cx)),
        };
        let (tone, state) = code_start::repo_state(repo, plan.sends(), now);
        let (mark, color) = match tone {
            Tone::Good => (AppIcon::Check, theme::SUCCESS),
            Tone::Warning => (AppIcon::CircleAlert, theme::ACCENT_TEXT_ON_SOFT),
            Tone::Problem => (AppIcon::CircleAlert, theme::DANGER),
        };
        let repo_name = div()
            .truncate()
            .font_family(theme::mono())
            .child(repo.name.clone());
        let row = cells([repo_name, from, marked(mark, color, div().child(state))]);
        table = table.child(row.py(px(9.)).border_t_1().border_color(c(theme::BORDER)));
    }
    table
}

/// What the machine cannot read online, and asking it again.
fn problem(
    shell: &Shell,
    subject: &Subject,
    line: Said,
    question: CodeQuestion,
    cx: &mut Context<Shell>,
) -> Div {
    let retry = button_with_icon(
        subject.id("code-again"),
        AppIcon::Refresh,
        tr("ui.machines.code.retry"),
        BtnKind::Secondary,
    )
    .flex_none();
    let machine = subject.machine.clone();
    let retry = if shell.checks.asking {
        disabled(retry)
    } else {
        retry.on_click(cx.listener(move |shell, _, window, cx| {
            shell.checks.asking = true;
            let question = question.clone();
            let there = Arc::clone(&shell.store.side(machine.as_ref()).client);
            // What it answers, a refusal included, is what the box shows next.
            let ask = move |there: &dyn ServiceClient| there.code_again(&question).err();
            description::spawn_on(there, window, cx, ask, |shell, answer, _, cx| {
                shell.checks.asking = false;
                if let Some(error) = answer {
                    shell.store.error = Some(error.into());
                }
                cx.notify();
            });
            cx.notify();
        }))
    };
    let content = div()
        .flex()
        .items_start()
        .gap_3()
        .child(words(line, true).flex_1().min_w_0())
        .child(retry);
    marked(AppIcon::CircleAlert, theme::DANGER, content)
}

fn card_look(view: Div, on: bool) -> Div {
    let edge = if on {
        theme::TEXT
    } else {
        theme::BORDER_STRONG
    };
    view.px_3()
        .py(px(10.))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(edge))
}

/// Starting from what the machine already has: never chosen for the human.
fn as_is(subject: &Subject, plan: &Plan, now: Timestamp, cx: &mut Context<Shell>) -> Div {
    let on = plan.starts_as_is();
    let lines = code_start::as_is_lines(plan, now).into_iter();
    let about = subject.clone();
    let tick = checkbox(subject.id("as-is"), tr("ui.machines.code.as_is"), on)
        .font_weight(FontWeight::SEMIBOLD)
        .on_click(cx.listener(move |shell, _, _, cx| {
            start::choose(shell, &about, |choices| choices.as_is = !on, cx);
        }));
    let card = card_look(div().flex().flex_col(), on)
        .bg(c(theme::SURFACE))
        .child(tick)
        .children(lines.map(|line| muted(line).pl(px(28.))));
    div().pl(px(INDENT)).child(card)
}

/// The commits only this computer has, newest first.
fn commits(repo: &RepoPlan) -> Div {
    let (listed, more) = code_start::own_commits(repo);
    let line = |(id, title): (String, String)| {
        let id = div()
            .flex_none()
            .font_family(theme::mono())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(id);
        div()
            .flex()
            .gap_3()
            .child(id)
            .child(div().min_w_0().truncate().child(title))
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pl(px(INDENT))
        .children(listed.into_iter().map(line))
        .children(more.map(muted))
}

/// One of the two ways to leave, as a card to choose.
fn way(
    subject: &Subject,
    id: &str,
    line: Said,
    on: bool,
    send: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (edge, fill) = if on {
        (theme::TEXT, theme::SURFACE_SOFT)
    } else {
        (theme::BORDER_STRONG, theme::SURFACE)
    };
    let round = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .mt(px(2.))
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(c(edge))
        .bg(c(theme::SURFACE))
        .children(on.then(|| div().size(px(8.)).rounded_full().bg(c(theme::TEXT))));
    let label = format!("{}. {}", line.text, line.detail);
    let about = subject.clone();
    let card = card_look(div().flex().flex_1().min_w_0(), on)
        .items_start()
        .gap(px(10.))
        .bg(c(fill))
        .child(round)
        .child(words(line, true).flex_1().min_w_0());
    focusable(
        card.id(subject.id(id))
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        start::choose(shell, &about, |choices| choices.send = send, cx);
    }))
}
