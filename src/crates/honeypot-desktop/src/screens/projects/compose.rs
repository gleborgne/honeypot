//! A new task written right under its project, or under its group. The human stays in the tree;
//! the full form (files, agent, other projects) is one click away and takes the words along.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;

use super::lines::indented;
use super::{fold, say, shown};
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use crate::screens::launch_checks::{self, Subject};
use crate::screens::new_task::{self, Outcome};
use crate::screens::pickers::Place;
use crate::screens::{description, pickers};
use honeypot_client::board::NewTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::launch_checks::Gate;
use honeypot_view::project_picker;
use honeypot_view::project_tree::Node;

pub(super) fn text_box(window: &mut Window, cx: &mut Context<Shell>) -> Entity<TextareaState> {
    let text = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(3, 12)
            .placeholder(tr("ui.tree.compose.placeholder"))
    });
    cx.subscribe_in(
        &text,
        window,
        |shell: &mut Shell, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                shell.tree.missing = None;
                cx.notify();
            }
        },
    )
    .detach();
    text
}

/// Opens the box under a line. Words already written go along.
pub(super) fn start(shell: &mut Shell, node: Node, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.tree.busy {
        return;
    }
    fold(node.key(), true, cx);
    let st = &mut shell.tree;
    st.compose = Some(node);
    st.missing = None;
    st.notice = None;
    st.show.set(true);
    st.text.update(cx, |i, cx| i.focus(window, cx));
    cx.notify();
}

fn links(shell: &Shell, node: &Node) -> Links {
    project_picker::toggle(&shell.store.tree, &Links::default(), node)
}

/// What "Create and launch" would start: the default recipe, in a worktree, on every repository.
fn subject(shell: &Shell, node: &Node) -> Option<Subject> {
    let scope = links(shell, node).scope(&shell.store.tree);
    let recipe = pickers::chosen(&shell.store, &scope, None);
    let mode = WorkMode::default();
    Subject::new(
        Place::Compose,
        None,
        &scope,
        recipe.as_deref(),
        mode,
        vec![],
    )
}

fn clear(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.tree;
    st.compose = None;
    st.missing = None;
    st.text.update(cx, |i, cx| i.set_value("", window, cx));
    cx.notify();
}

/// Goes on in the full form.
fn more(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(node) = shell.tree.compose.clone() else {
        return;
    };
    let links = links(shell, &node);
    let text = shell.tree.text.read(cx).value().to_string();
    clear(shell, window, cx);
    new_task::open(shell, window, cx);
    shell.new_task.go_on(links, text, window, cx);
}

fn submit(shell: &mut Shell, launch: bool, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(node) = shell.tree.compose.clone() else {
        return;
    };
    if shell.tree.busy {
        return;
    }
    cx.notify();
    let text = shell.tree.text.read(cx).value().trim().to_owned();
    let title = new_task::title_of(&text);
    if title.is_empty() {
        shell.tree.missing = Some("ui.new.need_text");
        return;
    }
    let links = links(shell, &node);
    let scope = links.scope(&shell.store.tree);
    if launch && scope.is_empty() {
        shell.tree.missing = Some("ui.new.need_project");
        return;
    }
    let subject = subject(shell, &node);
    let gate = launch_checks::gate(shell, subject.as_ref());
    let launch = match (launch, pickers::chosen(&shell.store, &scope, None)) {
        (false, _) => None,
        (true, Some(orchestration)) => {
            // The line above the buttons says why.
            let Gate::Open(end) = gate else {
                return;
            };
            Some(LaunchOptions {
                orchestration,
                end,
                ..Default::default()
            })
        }
        (true, None) => {
            shell.tree.missing = Some("ui.new.need_agent");
            return;
        }
    };
    shell.tree.busy = true;
    shell.store.error = None;
    let links_kept = links.clone();
    let new = NewTask {
        title: title.clone(),
        description: text,
        links,
    };
    let project = scope.first().cloned();
    let asked = launch.clone();
    description::spawn(
        shell,
        window,
        cx,
        move |client| new_task::create(client, new, project, Vec::new(), launch),
        move |shell, result, window, cx| {
            finish(shell, title, links_kept, asked, result, window, cx)
        },
    );
}

fn finish(
    shell: &mut Shell,
    title: String,
    links: Links,
    asked: Option<LaunchOptions>,
    result: ClientResult<Outcome>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.tree.busy = false;
    cx.notify();
    match result {
        // Nothing exists: the words stay in the box.
        Err(error) => shell.store.error = Some(error.into()),
        Ok(outcome) => {
            clear(shell, window, cx);
            shell.checks.done();
            // The task exists: the next try starts that one.
            if let (Some(options), Some(Err(error))) = (asked, &outcome.launched) {
                let recipe = Some(options.orchestration.clone());
                let task = outcome.task.clone();
                let dialog = LaunchDialog::new(task, title.clone(), links, recipe, &shell.store);
                shell.launch = Some(dialog.refused(options, error));
            }
            let text = trf("ui.tree.said.task", &[("name", title)]);
            say(shell, text, None, window, cx);
            shell.store.refresh();
        }
    }
}

pub(super) fn form(shell: &Shell, depth: usize, node: &Node, cx: &mut Context<Shell>) -> Div {
    let st = &shell.tree;
    let (label, name, font) = match node {
        Node::Group(id) => {
            let name = shell.store.tree.name(id).unwrap_or_default().to_owned();
            (tr("ui.tree.compose.group"), name, theme::sans())
        }
        Node::Project(id) => {
            let name = shell.store.project_name(id);
            (tr("ui.tree.compose.project"), name, theme::mono())
        }
        Node::Loose => return div(),
    };
    let what = trf("ui.tree.add_task", &[("name", name.clone())]);
    let left = match st.missing {
        Some(key) => div()
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .child(icon(AppIcon::CircleAlert, ICON_SMALL))
            .child(div().min_w_0().child(tr(key))),
        None => div()
            .flex()
            .items_center()
            .gap_1()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(div().flex_none().child(label))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(font)
                    .text_color(c(theme::TEXT))
                    .child(name),
            ),
    };
    let create = tall(button(
        "tree-create",
        tr("ui.new.create"),
        BtnKind::Secondary,
    ));
    let run = tall(button(
        "tree-create-launch",
        tr("ui.new.create_launch"),
        BtnKind::Primary,
    ));
    let subject = subject(shell, node);
    let checks = launch_checks::view(shell, subject.as_ref(), cx);
    let open = matches!(launch_checks::gate(shell, subject.as_ref()), Gate::Open(_));
    let (create, run) = if st.busy {
        (disabled(create), disabled(run))
    } else {
        (
            create.on_click(cx.listener(|this, _, window, cx| submit(this, false, window, cx))),
            if open {
                run.on_click(cx.listener(|this, _, window, cx| submit(this, true, window, cx)))
            } else {
                disabled(run)
            },
        )
    };
    let bar = div()
        .flex()
        .items_center()
        .gap_2()
        .child(left.flex_1().min_w_0().text_size(theme::text_secondary()))
        .child(
            square_button(
                "tree-more",
                AppIcon::Tune,
                vec![tr("ui.tree.compose.more")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(|this, _, window, cx| more(this, window, cx))),
        )
        .child(
            tall(button(
                "tree-compose-cancel",
                tr("ui.common.cancel"),
                BtnKind::Ghost,
            ))
            .on_click(cx.listener(|this, _, window, cx| clear(this, window, cx))),
        )
        .child(create)
        .child(run);
    let form = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_2()
        .my_2()
        .p(px(10.))
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::TEXT))
        .rounded(theme::radius_menu())
        .child(Textarea::new(&st.text).appearance(false).aria_label(what))
        .children(checks)
        .child(bar);
    shown(shell, indented(depth).child(form))
}
