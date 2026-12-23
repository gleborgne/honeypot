//! Step 3 of the first run and the done panel: the first project, the first task.

use std::time::Duration;

use gpui_kit::*;

use super::{Step, mono_meta, page, panel_title, scroll, stepper};
use crate::app::{Route, Shell};
use crate::harness_check;
use crate::screens::new_task;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// Opens the project form of the settings screen, then comes back to the done panel once the
/// first project exists. Leaving the settings screen without a project ends the first run.
fn create_first_project(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let before = shell.project.clone();
    shell.startup.ready = false;
    crate::screens::settings::open_create(shell, window, cx);
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let done = this.update(cx, |shell, cx| {
                // The form selects the project it created.
                if shell.project.is_some() && shell.project != before {
                    shell.startup.ready = true;
                    shell.startup.step = Step::Done;
                    cx.notify();
                    return true;
                }
                shell.route != Route::Settings
            });
            if done.unwrap_or(true) {
                break;
            }
        }
    })
    .detach();
}

// ---------------------------------------------------------------- step 3 and done

/// A calm line saying which harnesses of `used` are not installed, or `None`. For the screens
/// that show agents (header, agent page): call it with the harnesses they use.
pub fn harness_notice(used: &[&str]) -> Option<Div> {
    let text = harness_check::missing_notice(used)?;
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_MUTED))
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().pt(px(2.)).child(icon(AppIcon::Info, ICON_SMALL)))
            .child(div().flex_1().min_w_0().child(text)),
    )
}

fn first_project(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let root = shell
        .global
        .view
        .as_ref()
        .map(|v| v.active_root.display().to_string());
    let mut panel = card().w_full().p_6().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS))
            .child(div().child(tr("ui.onboarding.project.root_ready"))),
    );
    if let Some(root) = root {
        panel = panel.child(mono_meta(root));
    }
    panel = panel
        .child(
            div()
                .pt_2()
                .child(panel_title(tr("ui.onboarding.project.title"))),
        )
        .child(muted(tr("ui.onboarding.ready.help")))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .pt_1()
                .child(
                    button_with_icon(
                        "ready-first-project",
                        AppIcon::Plus,
                        tr("ui.onboarding.ready.first_project"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(create_first_project_click)),
                )
                .child(
                    button("ready-later", tr("ui.onboarding.later"), BtnKind::Secondary).on_click(
                        cx.listener(|shell, _, window, cx| {
                            shell.startup.ready = false;
                            shell.go(Route::Board, window, cx);
                        }),
                    ),
                ),
        );
    scroll("ready", page().child(stepper(Step::Project)).child(panel))
}

fn create_first_project_click(
    shell: &mut Shell,
    _: &ClickEvent,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    create_first_project(shell, window, cx);
}

fn done(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let project = shell
        .project
        .clone()
        .or_else(|| shell.store.projects.first().map(|p| p.id.clone()))
        .map(|p| crate::screens::settings::project_name(shell, &p));
    let mut panel = card().w_full().p_6().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS))
            .child(panel_title(tr("ui.onboarding.done.title"))),
    );
    if let Some(project) = project {
        panel =
            panel.child(div().child(trf("ui.onboarding.done.project", &[("project", project)])));
    }
    panel = panel.child(
        div()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(tr("ui.onboarding.done.next")),
    );
    // Said only when no harness at all can run an agent: the first task would wait forever.
    let none_installed = harness_check::KNOWN
        .iter()
        .all(|h| harness_check::is_missing(h));
    if none_installed && let Some(notice) = harness_notice(&harness_check::KNOWN) {
        panel = panel.child(notice);
    }
    panel = panel.child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .pt_1()
            .child(
                button_with_icon(
                    "done-new-task",
                    AppIcon::Plus,
                    tr("ui.onboarding.done.new_task"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.startup.ready = false;
                    shell.go(Route::Board, window, cx);
                    new_task::open(shell, window, cx);
                })),
            )
            .child(
                button("done-later", tr("ui.onboarding.later"), BtnKind::Secondary).on_click(
                    cx.listener(|shell, _, window, cx| {
                        shell.startup.ready = false;
                        shell.go(Route::Board, window, cx);
                    }),
                ),
            ),
    );
    scroll("done", page().child(stepper(Step::Done)).child(panel))
}

/// After the first root folder: the first project, then the done panel.
pub fn render_ready(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    if shell.startup.step == Step::Done || !shell.store.projects.is_empty() {
        done(shell, cx)
    } else {
        first_project(shell, cx)
    }
}
