//! The body of a permission card: what the agent wants to do, readable at a glance.
//!
//! A long command line is listed one command per row. What needs the permission stands out;
//! what only reads is greyed, and folded when there is much of it.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::choice_row;
use crate::app::Shell;
use honeypot_client::Decision;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self, Always, CommandStep, PermissionFacts, TagKind};

/// The body of the card. `said` is what the request itself gives: agent, tool, command, reason.
pub(super) fn body(
    shell: &mut Shell,
    decision: &Decision,
    facts: &PermissionFacts,
    said: [&String; 4],
    alerts: Option<Div>,
    cx: &mut Context<Shell>,
) -> Div {
    let [agent, tool, command, reason] = said;
    let mut body = div().flex().flex_col().gap_2().min_w_0().child(
        div()
            .text_size(theme::text_secondary())
            .child(viewmodel::wants_text(facts, agent, tool)),
    );
    // Why comes first: it says how to read the command.
    if !reason.is_empty() {
        body = body.child(muted(trf(
            "ui.inbox.permission.why",
            &[("reason", reason.clone())],
        )));
    }
    body = body.child(command_block(shell, decision, facts, command, cx));
    if facts.outside || facts.irreversible {
        let mut tags = div().flex().flex_wrap().items_center().gap_1p5();
        // The plain "run a command" is already said above: only what is worth a warning.
        for category in facts.categories.iter().filter(|c| c.irreversible()) {
            tags = tags.child(tag(tr(category.label_key()), TagKind::Bad));
        }
        if facts.outside {
            tags = tags.child(tag(tr("ui.permission.outside"), TagKind::Bad));
        }
        if facts.irreversible {
            tags = tags.child(tag(tr("ui.permission.irreversible"), TagKind::Bad));
        }
        body = body.child(tags);
    }
    if let Some(dir) = &facts.workdir {
        body = body.child(workdir_line(dir));
    }
    let shell = &*shell;
    let picked = shell.decisions.folders.get(&decision.id.to_string());
    let always = facts.always_in(picked.map(String::as_str));
    body.children(reach_row(decision, facts, picked, cx))
        .children(alerts)
        .child(choice_row(shell, decision, Some(&always), cx))
        .child(always_line(&always))
}

/// How far "Always" goes: the file asked, or one of its folders.
fn reach_row(
    decision: &Decision,
    facts: &PermissionFacts,
    picked: Option<&String>,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if facts.folders.is_empty() {
        return None;
    }
    let key = decision.id.to_string();
    let mut row = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .child(muted(tr("ui.permission.always.reach")));
    let reaches = std::iter::once(None).chain(facts.folders.iter().map(Some));
    for (ix, folder) in reaches.enumerate() {
        let id = format!("reach-{key}-{ix}");
        let selected = folder == picked;
        let chip = match folder {
            Some(folder) => with_tooltip(
                choice(id, viewmodel::folder_label(folder), selected),
                folder.clone().into(),
            ),
            None => choice(id, tr("ui.permission.always.file"), selected),
        };
        let (key, folder) = (key.clone(), folder.cloned());
        row = row.child(chip.on_click(cx.listener(move |shell, _, _, cx| {
            let folders = &mut shell.decisions.folders;
            match &folder {
                Some(folder) => folders.insert(key.clone(), folder.clone()),
                None => folders.remove(&key),
            };
            cx.notify();
        })));
    }
    Some(row)
}

/// The command, one simple command per row, with the button that shows it whole.
fn command_block(
    shell: &Shell,
    decision: &Decision,
    facts: &PermissionFacts,
    command: &str,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
    let open = shell.decisions.unfolded.contains(&key);
    // A file, an address, or a line that cannot be split: shown as it is.
    let whole = [CommandStep {
        text: facts.target.clone().unwrap_or_else(|| command.to_owned()),
        reads_only: false,
        kept: true,
    }];
    let steps = if facts.steps.is_empty() {
        &whole[..]
    } else {
        &facts.steps[..]
    };
    let (closed, hidden) = viewmodel::folded_steps(steps);
    let clips = closed.iter().any(|s| viewmodel::clipped(&s.text).is_some());
    let rows: Vec<&CommandStep> = if open { steps.iter().collect() } else { closed };
    // One command alone needs no mark in front.
    let marked = steps.len() > 1;
    let mut block = div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .p_3()
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_SOFT))
        .border_1()
        .border_color(c(theme::BORDER))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(ix, step)| step_row(&key, ix, step, marked, open)),
        );
    if hidden > 0 || clips {
        let (icon, label) = if open {
            (AppIcon::ChevronDown, tr("ui.permission.show_less"))
        } else if clips {
            (AppIcon::ChevronRight, tr("ui.permission.show_all"))
        } else {
            (AppIcon::ChevronRight, trn("ui.permission.reads", hidden))
        };
        block = block.child(
            focusable(div().id(SharedString::from(format!("command-fold-{key}"))))
                .rounded(theme::radius_tiny())
                .role(Role::Button)
                .aria_label(label.clone())
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .hover(|s| s.text_color(c(theme::TEXT)))
                .child(icon_colored(icon, ICON_SMALL, theme::TEXT_SUBTLE))
                .child(label)
                .on_click(cx.listener(move |shell, _, _, cx| {
                    if !shell.decisions.unfolded.remove(&key) {
                        shell.decisions.unfolded.insert(key.clone());
                    }
                    cx.notify();
                })),
        );
    }
    block
}

/// One command: a mark, then its text, wrapped inside the card.
fn step_row(key: &str, ix: usize, step: &CommandStep, marked: bool, open: bool) -> Div {
    let text = if open {
        step.text.clone()
    } else {
        viewmodel::clipped(&step.text).unwrap_or_else(|| step.text.clone())
    };
    let (icon, color) = if step.reads_only {
        (AppIcon::Preview, theme::TEXT_SUBTLE)
    } else {
        (AppIcon::Terminal, theme::TEXT)
    };
    div()
        .flex()
        .items_start()
        .gap_2()
        .min_w_0()
        .when(marked, |row| {
            let mark = div()
                .id(SharedString::from(format!("command-mark-{key}-{ix}")))
                .flex_none()
                .pt(px(3.))
                .child(icon_colored(icon, ICON_SMALL, color));
            row.child(if step.reads_only {
                with_tooltip(mark, tr("ui.permission.reads_only"))
            } else {
                mark
            })
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme::mono())
                .text_size(theme::text_log())
                .text_color(c(color))
                .child(selectable(format!("command-text-{key}-{ix}"), text)),
        )
}

fn workdir_line(dir: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .min_w_0()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon_colored(
            AppIcon::Worktree,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .child(div().flex_none().child(tr("ui.permission.workdir")))
        .child(div().min_w_0().truncate().font_family(theme::mono()).child(
            viewmodel::display_path(dir, viewmodel::user_home().as_deref()),
        ))
}

/// What the two "Always" buttons remember, one command per row, inside the card.
fn always_line(always: &Always) -> Div {
    let line = div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(viewmodel::always_text(always));
    match always {
        Always::These(items) => line.children(items.iter().map(|item| {
            div()
                .min_w_0()
                .font_family(theme::mono())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(viewmodel::clipped(item).unwrap_or_else(|| item.clone()))
        })),
        _ => line,
    }
}

/// The same, for the tooltip of an "Always" button: the card itself lists the commands.
pub(super) fn always_tip(always: &Always) -> SharedString {
    match always {
        Always::These(items) if items.len() == 1 && items[0].chars().count() <= 60 => {
            format!("{} {}", viewmodel::always_text(always), items[0]).into()
        }
        Always::These(_) => tr("ui.permission.always.listed"),
        _ => viewmodel::always_text(always).into(),
    }
}
