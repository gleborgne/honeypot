//! The command palette (Ctrl+K): a field over the screen that finds a task, a project, a group, an
//! agent or a document, and after a `>` the actions of the open task and of the app. What it
//! finds and in which order comes from `honeypot_view::quick_open` and
//! `honeypot_view::palette_commands`; what a line does is in `run`.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::{ProjectId, RequestId, TaskId};

use crate::app::Shell;
use crate::service_process::ServiceState;
use honeypot_client::{AgentDetail, Scope};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::palette_commands::{self as commands, Line};
use honeypot_view::quick_open::{self, Results, Target};
use honeypot_view::task_filter::words;
use honeypot_view::text_search::find;
use honeypot_view::viewmodel::TagKind;

mod run;

/// What is listed under the field.
enum Listed {
    Results(Results),
    Actions(Vec<Line>),
}

impl Listed {
    fn len(&self) -> usize {
        match self {
            Self::Results(results) => results.found.len(),
            Self::Actions(lines) => lines.len(),
        }
    }
}

/// The line chosen, kept when the list is read again.
#[derive(Clone, PartialEq)]
enum Chosen {
    Target(Target),
    Command(commands::Command),
}

pub struct Palette {
    pub open: bool,
    /// What had the keyboard before.
    back: Option<WeakFocusHandle>,
    input: Entity<InputState>,
    cursor: usize,
    scroll: ScrollHandle,
    listed: Listed,
    /// The task the actions are about, with the request it waited on when they were listed.
    about: Option<(TaskId, Option<RequestId>)>,
    agents: Vec<(Option<ProjectId>, AgentDetail)>,
}

impl Palette {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.palette.placeholder")));
        cx.subscribe_in(
            &input,
            window,
            |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change if shell.palette.open => {
                    shell.palette.cursor = 0;
                    shell.palette.scroll.scroll_to_item(0);
                    list(shell, cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if shell.palette.open => {
                    run::chosen(shell, shell.palette.cursor, window, cx)
                }
                _ => {}
            },
        )
        .detach();
        Self {
            open: false,
            back: None,
            input,
            cursor: 0,
            scroll: ScrollHandle::new(),
            listed: Listed::Results(Results::default()),
            about: None,
            agents: Vec::new(),
        }
    }

    fn chosen(&self) -> Option<Chosen> {
        match &self.listed {
            Listed::Results(results) => {
                let found = results.found.get(self.cursor)?;
                Some(Chosen::Target(found.entry.target.clone()))
            }
            Listed::Actions(lines) => {
                let line = lines.get(self.cursor)?;
                Some(Chosen::Command(line.command.clone()))
            }
        }
    }
}

/// Opens it, unless something else already asks the human an answer.
pub fn open(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    // A menu that only filters gives way.
    let menu = std::mem::take(&mut shell.project_menu);
    let up = matches!(shell.service.state(), ServiceState::Running { .. });
    if shell.palette.open || !up || shell.startup.ready || crate::focus::overlay_open(shell) {
        shell.project_menu = menu;
        return;
    }
    shell.shortcuts.cancel();
    shell.palette.back = window.focused(cx).map(|handle| handle.downgrade());
    shell.palette.open = true;
    shell.palette.input.update(cx, |field, cx| {
        field.set_value("", window, cx);
        field.focus(window, cx);
    });
    write("", shell, cx);
    cx.notify();
}

/// Closes it and gives the keyboard back to what had it.
pub fn close(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.palette.open = false;
    let back = shell.palette.back.take().and_then(|h| h.upgrade());
    shell.take_focus(back, window, cx);
    cx.notify();
}

/// The list starts again from the top, with all there is to find now.
fn write(query: &str, shell: &mut Shell, cx: &App) {
    shell.palette.cursor = 0;
    shell.palette.scroll.scroll_to_item(0);
    shell.palette.agents = agents(shell);
    list_for(shell, query, cx);
}

/// Something changed in the service: the same words, the same line chosen when it is still there.
pub fn reload(shell: &mut Shell, cx: &App) {
    if !shell.palette.open {
        return;
    }
    let chosen = shell.palette.chosen();
    shell.palette.agents = agents(shell);
    list(shell, cx);
    let st = &mut shell.palette;
    let at = chosen.and_then(|chosen| match (&st.listed, chosen) {
        (Listed::Results(results), Chosen::Target(target)) => {
            let mut found = results.found.iter();
            found.position(|found| found.entry.target == target)
        }
        (Listed::Actions(lines), Chosen::Command(command)) => {
            lines.iter().position(|line| line.command == command)
        }
        _ => None,
    });
    st.cursor = at.unwrap_or(0);
}

/// The agents of the root folder, then the ones each project has in its own folder. Read from the
/// cache: what is missing comes with the next change.
fn agents(shell: &Shell) -> Vec<(Option<ProjectId>, AgentDetail)> {
    let client = &shell.store.client;
    let everywhere = client.agents(None).unwrap_or_default();
    let mut agents: Vec<_> = everywhere.into_iter().map(|agent| (None, agent)).collect();
    for project in &shell.store.projects {
        let own = client.agents(Some(&project.id)).unwrap_or_default();
        let own = own.into_iter().filter(|a| a.scope == Scope::Project);
        agents.extend(own.map(|agent| (Some(project.id.clone()), agent)));
    }
    agents
}

/// Finds again what answers the words typed. Kept, so that drawing never searches.
fn list(shell: &mut Shell, cx: &App) {
    let query = shell.palette.input.read(cx).value();
    list_for(shell, &query, cx);
}

fn list_for(shell: &mut Shell, query: &str, cx: &App) {
    if let Some(query) = query.trim_start().strip_prefix('>') {
        let (about, lines) = run::lines(shell, cx);
        shell.palette.about = about;
        shell.palette.listed = Listed::Actions(commands::search(lines, query));
        return;
    }
    let store = &shell.store;
    let entries = quick_open::entries(
        &store.board,
        &store.projects,
        &store.tree,
        &shell.palette.agents,
    );
    shell.palette.listed = Listed::Results(quick_open::search(entries, query));
}

/// Up or down in the list, from one end to the other.
pub fn step(shell: &mut Shell, up: bool, cx: &mut Context<Shell>) {
    let st = &mut shell.palette;
    let count = st.listed.len();
    if count != 0 {
        st.cursor = (st.cursor + if up { count - 1 } else { 1 }) % count;
        st.scroll.scroll_to_item(st.cursor);
        cx.notify();
    }
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.palette;
    let typed = st.input.read(cx).value();
    let actions = matches!(st.listed, Listed::Actions(_));
    let query = typed.trim_start().trim_start_matches('>').trim().to_owned();
    let bare = words(&query).next().is_none();

    let mut rows = div()
        .id("palette-results")
        .role(Role::ListBox)
        .aria_label(tr(if actions {
            "ui.palette.actions"
        } else {
            "ui.palette.open"
        }))
        .flex()
        .flex_col()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&st.scroll);
    let mut more = 0;
    match &st.listed {
        Listed::Results(results) => {
            more = results.more;
            for (at, found) in results.found.iter().enumerate() {
                let entry = &found.entry;
                let closed = entry.closed.then(|| tr("ui.palette.closed").to_string());
                let known = [found.matched.clone(), Some(entry.scope.clone()), closed];
                let detail: Vec<_> = known.into_iter().flatten().collect();
                rows = rows.child(row(
                    at,
                    at == st.cursor,
                    entry.kind.icon(),
                    &entry.name,
                    &detail.join(" · "),
                    Some(entry.kind.label()),
                    &query,
                    cx,
                ));
            }
        }
        Listed::Actions(lines) => {
            for (at, line) in lines.iter().enumerate() {
                rows = rows.child(row(
                    at,
                    at == st.cursor,
                    line.command.icon(),
                    &line.label,
                    &line.scope,
                    None,
                    &query,
                    cx,
                ));
            }
        }
    }
    let list = if st.listed.len() == 0 {
        let text = match (actions, bare) {
            (true, _) => trf("ui.palette.no_action", &[("query", query)]),
            (false, true) => tr("ui.palette.no_task"),
            (false, false) => trf("ui.palette.none", &[("query", query)]),
        };
        muted(text).py_6().text_center().into_any_element()
    } else {
        rows.into_any_element()
    };
    let hint = if actions {
        "ui.palette.hint_actions"
    } else {
        "ui.palette.hint"
    };
    let field = Input::new(&st.input)
        .prefix(icon_colored(AppIcon::Search, ICON, theme::TEXT_SUBTLE))
        .aria_label(tr("ui.palette.open"))
        .min_h(px(TALL));
    let head = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(field))
        .child(
            dialog_close("palette-close", true)
                .on_click(cx.listener(|this, _, window, cx| close(this, window, cx))),
        );
    let title = (!actions && bare && st.listed.len() != 0)
        .then(|| muted(tr("ui.palette.recent")).px_2().flex_none());
    let panel = modal_panel(680.)
        .gap_2()
        .max_h_full()
        .on_mouse_down_out(cx.listener(|this, _, window, cx| close(this, window, cx)))
        .child(head)
        .children(title)
        .child(list)
        .children((more != 0).then(|| muted(trn("ui.palette.more", more)).px_2().flex_none()))
        .child(
            muted(tr(hint))
                .flex_none()
                .text_size(theme::text_meta())
                .px_2()
                .pt_2()
                .border_t_1()
                .border_color(c(theme::BORDER)),
        );
    // The top stays in place while the list grows and shrinks under the words.
    let room = div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .h(relative(0.8))
        .child(panel);
    modal("command-palette", room)
}

/// A line of the list. The keyboard stays in the field: the arrows move the line chosen.
#[allow(clippy::too_many_arguments)]
fn row(
    at: usize,
    chosen: bool,
    sign: AppIcon,
    name: &str,
    detail: &str,
    kind: Option<String>,
    query: &str,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let spoken = [Some(name), Some(detail), kind.as_deref()];
    let spoken: Vec<&str> = spoken.into_iter().flatten().collect();
    let mut line = div()
        .id(("palette-line", at))
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_2()
        .py(px(7.))
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::ListBoxOption)
        .aria_label(spoken.join(", "))
        .aria_selected(chosen)
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        // The keyboard stays in the field, or the way back would be lost.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(cx.listener(move |this, _, window, cx| run::chosen(this, at, window, cx)))
        .child(icon_colored(sign, ICON, theme::TEXT_SUBTLE).flex_none())
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(marked(name, query)))
                .children((!detail.is_empty()).then(|| {
                    div()
                        .truncate()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(marked(detail, query))
                })),
        )
        .children(kind.map(|kind| tag(kind, TagKind::Info)));
    if chosen {
        line = line.bg(c(theme::SURFACE_MUTED));
    }
    line
}

/// `text` with every word of the query marked in it.
fn marked(text: &str, query: &str) -> StyledText {
    let mut found: Vec<_> = words(query).filter_map(|word| find(text, word)).collect();
    found.sort_by_key(|range| (range.start, range.end));
    let mut end = 0;
    found.retain(|range| {
        let apart = range.start >= end;
        if apart {
            end = range.end;
        }
        apart
    });
    let style = HighlightStyle {
        font_weight: Some(FontWeight::SEMIBOLD),
        background_color: Some(c(theme::ACCENT).opacity(0.35)),
        ..Default::default()
    };
    StyledText::new(text.to_owned()).with_highlights(found.into_iter().map(|range| (range, style)))
}

/// Opens it with these words in it, for `--screen` (mock).
pub fn demo(shell: &mut Shell, query: &str, window: &mut Window, cx: &mut Context<Shell>) {
    open(shell, window, cx);
    let input = shell.palette.input.clone();
    input.update(cx, |field, cx| field.set_value(query, window, cx));
    write(query, shell, cx);
}
