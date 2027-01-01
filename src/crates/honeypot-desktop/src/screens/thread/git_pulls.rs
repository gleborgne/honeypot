//! The pull requests of the task, on top of the "Git" section: those still open with their tests
//! and their review, then the trace of those that were merged or closed.

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::screens::cut_notice;
use honeypot_client::{ServiceClient, SheetChange};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::project_sheet::pulls::Sign;
use honeypot_view::task_pulls::{self, PullRow};
use honeypot_view::viewmodel::TagKind;

const SIDE: f32 = 14.;

/// Through the cache: it never waits.
pub(super) fn read(shell: &mut Shell, client: &dyn ServiceClient, task: &TaskId) {
    let projects = shell.store.board_task(task).map(|t| t.projects.clone());
    let read = projects.into_iter().flatten();
    // A project that is gone, or an older service on another machine, has none to show.
    let read: Vec<_> = read.map(|p| client.project_pulls(&p)).collect();
    let waits = |one: &Result<_, _>| matches!(one, Err(honeypot_client::ClientError::Loading));
    if !read.iter().any(waits) {
        shell.thread.pulls = read.into_iter().flatten().collect();
    }
}

pub(super) fn rows(shell: &Shell) -> Vec<PullRow> {
    let Some(task) = &shell.thread.task else {
        return Vec::new();
    };
    task_pulls::of_task(task, &shell.thread.pulls)
}

/// `None`: the task never opened one.
pub(super) fn section(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let rows = rows(shell);
    if rows.is_empty() {
        return None;
    }
    let refresh = square_button(
        "git-pulls-refresh",
        AppIcon::Refresh,
        vec![tr("ui.sheet.pulls.refresh")],
        SquareKind::Ghost,
    )
    .size(px(32.));
    let refresh = match cut_notice::open_is_quiet(shell) {
        true => disabled(refresh),
        false => refresh.on_click(cx.listener(|this, _, window, cx| ask_site(this, window, cx))),
    };
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(40.))
        .pl(px(SIDE))
        .pr(px(8.))
        .child(
            div()
                .text_size(theme::text_secondary())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.thread.git.pulls")),
        )
        .child(
            div()
                .flex_1()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(rows.len().to_string()),
        )
        .child(refresh);
    let rows = rows.into_iter().enumerate();
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .pb_1p5()
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(head)
            .children(rows.map(|(ix, row)| pull_row(ix, row, cx))),
    )
}

/// A click opens it on its site.
fn pull_row(ix: usize, row: PullRow, cx: &mut Context<Shell>) -> Stateful<Div> {
    let url = row.url.clone();
    let ink = match row.over {
        true => theme::TEXT_STRONG_MUTED,
        false => theme::TEXT,
    };
    let line = with_tooltip_lines(
        div().id(("git-pull", ix)),
        vec![
            row.title.clone().into(),
            row.branch.clone().into(),
            row.open.clone().into(),
        ],
    );
    focusable(line)
        .flex()
        .items_start()
        .gap_2()
        .mx(px(6.))
        .px(px(SIDE - 6.))
        .py(px(6.))
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(format!("{}, {}", row.title, row.open))
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |shell, _, _, cx| {
            // The address comes from the site: only a web page is opened.
            if !url.starts_with("https://") && !url.starts_with("http://") {
                return;
            }
            if let Err(why) = crate::opener::open_url(&url) {
                shell.store.error = Some(why.into());
            }
            cx.notify();
        }))
        .child(div().flex_none().pt(px(3.)).child(icon_colored(
            AppIcon::PullRequest,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(2.))
                .child(div().truncate().text_color(c(ink)).child(row.title))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(10.))
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(row.route)
                        .children(row.signs.into_iter().map(|sign| sign_words(ix, sign))),
                ),
        )
}

fn sign_words(ix: usize, sign: Sign) -> Div {
    let ink = match sign.kind {
        TagKind::Ok => theme::SUCCESS_TEXT,
        TagKind::Bad => theme::DANGER,
        _ => theme::TEXT_STRONG_MUTED,
    };
    let mark = match sign.icon {
        AppIcon::Spinner => {
            spinner(SharedString::from(format!("git-pull-sign-{ix}"))).into_any_element()
        }
        name => icon_colored(name, ICON_SMALL, ink).into_any_element(),
    };
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_color(c(ink))
        .child(mark)
        .child(sign.text)
}

/// Reads the sites of the projects of the task now rather than at the next turn.
fn ask_site(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let projects = shell.store.board_task(&task).map(|t| t.projects.clone());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| {
            for project in projects.into_iter().flatten() {
                client.change_sheet(&project, SheetChange::RefreshPulls)?;
            }
            Ok(())
        },
        |shell, (), _, cx| {
            shell.store.refresh();
            cx.notify();
        },
    );
}
