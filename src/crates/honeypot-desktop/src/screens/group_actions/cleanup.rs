//! On-demand measurements for the current board selection. One request at a time,
//! on the machine owning the task. Closing the panel cancels the rest of the scan.

use super::*;
use honeypot_ui::checkbox::{tick_all, tick_mark};
use honeypot_view::cleanup::{Entry, GROUPS, Ticked, Usage};

pub struct Cleanup {
    usage: Usage,
    scan: Arc<()>,
    minimized: bool,
}

fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(panel) = &mut shell.cleanup {
        panel.minimized = false;
        return cx.notify();
    }
    let board = task_filter::filtered(shell);
    let entries = GROUPS.into_iter().flat_map(|group| {
        let rows = board.rows(group).iter();
        rows.map(move |row| Entry::new(row.task.id.clone(), group, row.task.title.clone()))
    });
    shell.cleanup = Some(Cleanup {
        usage: Usage {
            entries: entries.collect(),
        },
        scan: Arc::new(()),
        minimized: false,
    });
    measure(shell, window, cx);
    cx.notify();
}

fn measure(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(panel) = &shell.cleanup else { return };
    let Some(index) = panel.usage.entries.iter().position(|e| e.bytes.is_none()) else {
        return;
    };
    let scan = Arc::clone(&panel.scan);
    let id = panel.usage.entries[index].id.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&id).client),
        window,
        cx,
        move |client| client.task_bytes(&id),
        move |shell, result, window, cx| {
            let Some(panel) = shell
                .cleanup
                .as_mut()
                .filter(|p| Arc::ptr_eq(&scan, &p.scan))
            else {
                return;
            };
            panel.usage.entries[index].bytes = Some(result.map_err(|_| ()));
            measure(shell, window, cx);
            cx.notify();
        },
    );
}

pub fn close(shell: &mut Shell) -> bool {
    if shell.cleanup.as_ref().is_some_and(|p| !p.minimized) {
        shell.cleanup = None;
        return true;
    }
    false
}

pub fn button_in_bar(shell: &Shell, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    if shell.group_batch.is_some() {
        return None;
    }
    let label = tr("ui.group_actions.cleanup");
    let busy = shell.cleanup.as_ref().is_some_and(|p| p.usage.measuring());
    let button = focusable(
        div()
            .id("cleanup")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .children(busy.then(|| spinner("cleanup-progress")))
            .children((!busy).then(|| icon_colored(AppIcon::CleanUp, 15., theme::TEXT_SUBTLE)))
            .on_click(cx.listener(|this, _, window, cx| open(this, window, cx))),
    );
    Some(with_tooltip(button, label))
}

fn section(usage: &Usage, group: Group, cx: &mut Context<Shell>) -> Div {
    let count = usage.of(group).count();
    let title = format!("{} ({count})", tr(group.title_key()));
    let section = div().flex().flex_col().flex_none();
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .pb_1()
        .font_weight(FontWeight::SEMIBOLD);
    if count == 0 {
        return section
            .child(head.child(title))
            .child(muted(tr("ui.group_actions.empty")));
    }
    let on = match usage.ticked(group) {
        Ticked::None => Some(false),
        Ticked::Some => None,
        Ticked::All => Some(true),
    };
    let all = tick_all(format!("cleanup-all-{group:?}"), title, on)
        .flex_1()
        .min_w_0()
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(panel) = &mut this.cleanup {
                panel.usage.toggle_group(group);
            }
            cx.notify();
        }));
    section
        .child(head.child(all).child(usage.total(group)).pr_2())
        .children(usage.of(group).map(|entry| row(entry, cx)))
}

/// The whole line ticks the task.
fn row(entry: &Entry, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = entry.id.clone();
    let toggled = if entry.ticked {
        Toggled::True
    } else {
        Toggled::False
    };
    focusable(
        div()
            .id(SharedString::from(format!("cleanup-tick-{id}")))
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .min_h(px(32.))
            .pr_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::CheckBox)
            .aria_label(entry.title.clone())
            .aria_toggled(toggled)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
    .child(tick_mark(entry.ticked))
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(entry.title.clone()),
    )
    .child(muted(entry.size()).flex_none())
    .on_click(cx.listener(move |this, _, _, cx| {
        if let Some(panel) = &mut this.cleanup {
            panel.usage.toggle(&id);
        }
        cx.notify();
    }))
}

/// What is ticked, and the way to its deletion: the next dialog says what would be lost.
fn foot(usage: &Usage, cx: &mut Context<Shell>) -> Div {
    let hide = button(
        "cleanup-hide",
        tr("ui.group_actions.hide"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        if let Some(panel) = &mut this.cleanup {
            panel.minimized = true;
        }
        cx.notify();
    }));
    let chosen = usage.chosen();
    let inspect = button(
        "cleanup-inspect",
        tr("ui.group_actions.inspect"),
        BtnKind::Primary,
    );
    let inspect = if chosen.is_empty() {
        disabled_primary(inspect)
    } else {
        inspect.on_click(cx.listener(move |this, _, window, cx| {
            this.cleanup = None;
            ask(this, &GROUPS, GroupAction::Delete, &chosen, window, cx);
            cx.notify();
        }))
    };
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(muted(usage.chosen_words()).flex_1().min_w(px(160.)))
        .child(hide)
        .child(inspect)
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let panel = shell.cleanup.as_ref().filter(|p| !p.minimized)?;
    let x = dialog_close("cleanup-x", true).on_click(cx.listener(|this, _, _, cx| {
        close(this);
        cx.notify();
    }));
    let sections = GROUPS.map(|group| section(&panel.usage, group, cx));
    let body = modal_panel(620.)
        .child(dialog_title(tr("ui.group_actions.usage"), x))
        .child(muted(tr("ui.group_actions.estimate")))
        .child(list("cleanup-list").gap_4().children(sections))
        .child(foot(&panel.usage, cx));
    Some(modal("cleanup-panel", body))
}
