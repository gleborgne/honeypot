//! On-demand measurements for the current board selection. One request at a time,
//! on the machine owning the task. Closing the panel cancels the rest of the scan.

use super::*;
use honeypot_view::project_sheet::size_words;

pub struct Cleanup {
    entries: Vec<Entry>,
    scan: Arc<()>,
    minimized: bool,
}

struct Entry {
    id: TaskId,
    group: Group,
    title: String,
    bytes: Option<Result<u64, ()>>,
}

impl Cleanup {
    fn measuring(&self) -> bool {
        self.entries.iter().any(|e| e.bytes.is_none())
    }
}

fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(panel) = &mut shell.cleanup {
        panel.minimized = false;
        return cx.notify();
    }
    let board = task_filter::filtered(shell);
    let entries = [Group::Closed, Group::Finished]
        .into_iter()
        .flat_map(|group| {
            board.rows(group).iter().map(move |row| Entry {
                id: row.task.id.clone(),
                title: row.task.title.clone(),
                group,
                bytes: None,
            })
        })
        .collect();
    shell.cleanup = Some(Cleanup {
        entries,
        scan: Arc::new(()),
        minimized: false,
    });
    measure(shell, window, cx);
    cx.notify();
}

fn measure(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(panel) = &shell.cleanup else { return };
    let Some(index) = panel.entries.iter().position(|e| e.bytes.is_none()) else {
        return;
    };
    let scan = Arc::clone(&panel.scan);
    let id = panel.entries[index].id.clone();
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
            panel.entries[index].bytes = Some(result.map_err(|_| ()));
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
    let busy = shell.cleanup.as_ref().is_some_and(Cleanup::measuring);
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

fn section(panel: &Cleanup, group: Group, cx: &mut Context<Shell>) -> Div {
    let entries: Vec<_> = panel.entries.iter().filter(|e| e.group == group).collect();
    let mut head = div()
        .flex()
        .items_center()
        .gap_2()
        .font_weight(FontWeight::SEMIBOLD)
        .child(
            div()
                .flex_1()
                .child(format!("{} ({})", tr(group.title_key()), entries.len())),
        );
    let section = div().flex().flex_col().flex_none().gap_2();
    if entries.is_empty() {
        return section
            .child(head)
            .child(muted(tr("ui.group_actions.empty")));
    }
    let ids: Vec<_> = entries.iter().map(|e| e.id.clone()).collect();
    let measured: Vec<_> = entries.iter().filter_map(|e| e.bytes?.ok()).collect();
    let total = if entries.iter().any(|e| e.bytes.is_none()) {
        tr("ui.group_actions.measure")
    } else if measured.is_empty() {
        tr("ui.group_actions.missing")
    } else if measured.len() == entries.len() {
        size_words(measured.iter().sum()).into()
    } else {
        trf(
            "ui.group_actions.partial",
            &[
                ("n", (entries.len() - measured.len()).to_string()),
                ("size", size_words(measured.iter().sum())),
            ],
        )
    };
    head = head.child(total).child(
        button(
            SharedString::from(format!("cleanup-{group:?}")),
            tr("ui.group_actions.inspect"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            this.cleanup = None;
            ask(this, group, GroupAction::Delete, &ids, window, cx);
            cx.notify();
        })),
    );
    section.child(head).children(entries.iter().map(|e| {
        let size = match e.bytes {
            None => tr("ui.group_actions.measure"),
            Some(Ok(bytes)) => size_words(bytes).into(),
            Some(Err(_)) => tr("ui.group_actions.missing"),
        };
        div()
            .flex()
            .gap_2()
            .child(div().flex_1().min_w_0().truncate().child(e.title.clone()))
            .child(muted(size))
    }))
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let panel = shell.cleanup.as_ref().filter(|p| !p.minimized)?;
    let x = dialog_close("cleanup-x", true).on_click(cx.listener(|this, _, _, cx| {
        close(this);
        cx.notify();
    }));
    let body = modal_panel(620.)
        .child(dialog_title(tr("ui.group_actions.usage"), x))
        .child(muted(tr("ui.group_actions.estimate")))
        .child(
            list("cleanup-list")
                .gap_4()
                .child(section(panel, Group::Closed, cx))
                .child(section(panel, Group::Finished, cx)),
        )
        .child(
            div().flex().justify_end().child(
                button(
                    "cleanup-hide",
                    tr("ui.group_actions.hide"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(panel) = &mut this.cleanup {
                        panel.minimized = true;
                    }
                    cx.notify();
                })),
            ),
        );
    Some(modal("cleanup-panel", body))
}
