//! How "Create and launch" starts the task: the model and the effort of the agent, where it works,
//! in which repos.

use std::collections::HashSet;

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::screens::agent_review;
use crate::screens::engine_fields::ModelPlace;
use crate::screens::launch;
use crate::screens::launch_checks::{Start, Subject};
use crate::screens::launch_engine;
use crate::screens::pickers::Place;
use crate::screens::repo_choice;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;

pub(super) struct Options {
    engine: Option<launch_engine::Fields>,
    mode: WorkMode,
    /// Repos left out of the run.
    without: HashSet<String>,
    /// "Ask for a review at the end". `None`: as the last launch of the project.
    agent_review: Option<bool>,
}

fn access(shell: &mut Shell) -> Option<&mut Option<launch_engine::Fields>> {
    Some(&mut shell.new_task.options.engine)
}
impl Options {
    pub(super) fn new() -> Self {
        Self {
            engine: None,
            mode: WorkMode::default(),
            without: HashSet::new(),
            agent_review: None,
        }
    }

    /// The next task starts from the settings of its agent.
    pub(super) fn reset(&mut self) {
        self.engine = None;
        self.mode = WorkMode::default();
        self.without.clear();
        self.agent_review = None;
    }

    /// `repos`: those of the projects of the task.
    pub(super) fn of_launch(
        &self,
        orchestration: String,
        repos: &[String],
        start: &Start,
        cx: &App,
    ) -> LaunchOptions {
        LaunchOptions {
            points: vec![],
            orchestration,
            mode: self.mode,
            repos: launch::repos_kept(repos, &self.without),
            engine: self.engine.as_ref().and_then(|e| e.choice(cx)),
            end: start.end.clone(),
            code: start.code(),
            // What the box shows: read from its project by the caller.
            agent_review: None,
            chat: None,
        }
    }
}

/// What "Create and launch" would start.
pub(super) fn subject(
    shell: &Shell,
    scope: &[ProjectId],
    launcher: Option<&str>,
) -> Option<Subject> {
    let st = &shell.new_task.options;
    let repos = launch::repos_kept(
        &launch::repos_of(Place::NewTask.side(shell), scope),
        &st.without,
    );
    let machine = shell.new_task.machine.clone();
    Subject::new(
        Place::NewTask,
        None,
        machine,
        scope,
        launcher,
        st.engine.as_ref().and_then(|e| e.harness),
        st.mode,
        repos,
    )
}

/// Another agent, or its file changed: the fields show what it says.
pub(super) fn sync(
    shell: &mut Shell,
    scope: &[ProjectId],
    launcher: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    launch_engine::sync(shell, Place::NewTask, scope, launcher, access, window, cx);
    let repos = launch::repos_of(Place::NewTask.side(shell), scope);
    let st = &mut shell.new_task.options;
    // Another project: a repo left out must not leave the run without any.
    st.without.retain(|repo| repos.contains(repo));
    if !repos.is_empty() && st.without.len() >= repos.len() {
        st.without.clear();
    }
}
fn mode_key(mode: WorkMode) -> &'static str {
    match mode {
        WorkMode::Worktree => "ui.mode.worktree",
        WorkMode::CurrentBranch => "ui.mode.current_branch",
    }
}

fn field(title: &str, content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(280.))
        .gap_1p5()
        .child(section_label(tr(title)))
        .child(content)
}

fn modes(st: &Options, cx: &mut Context<Shell>) -> Div {
    let mut row = div().flex().flex_wrap().gap_2();
    for (id, mode) in [
        ("new-worktree", WorkMode::Worktree),
        ("new-branch", WorkMode::CurrentBranch),
    ] {
        row = row.child(
            choice(id, tr(mode_key(mode)), st.mode == mode).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.new_task.options.mode = mode;
                    cx.notify();
                },
            )),
        );
    }
    row
}

/// What "Create and launch" says of the review: what the box shows.
pub(super) fn review_answer(shell: &Shell, scope: &[ProjectId]) -> Option<bool> {
    let chosen = shell.new_task.options.agent_review;
    agent_review::launch_answer(shell, Place::NewTask, scope.first(), chosen)
}

/// "Ask for a review at the end".
pub(super) fn review(shell: &Shell, scope: &[ProjectId], cx: &mut Context<Shell>) -> Option<Div> {
    let chosen = shell.new_task.options.agent_review;
    agent_review::launch_option(
        shell,
        Place::NewTask,
        scope.first(),
        chosen,
        |shell, on| shell.new_task.options.agent_review = Some(on),
        cx,
    )
}

/// Launch settings are always visible in the scrollable section.
pub(super) fn section(shell: &Shell, scope: &[ProjectId], cx: &mut Context<Shell>) -> Div {
    let st = &shell.new_task.options;
    let repos = launch::repos_of(Place::NewTask.side(shell), scope);
    let view = div().flex().flex_col().gap_3().child(
        div()
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.new.options")),
    );
    let engine = launch_engine::render(shell, st.engine.as_ref(), ModelPlace::NewTask, access, cx);
    fn without(shell: &mut Shell) -> Option<&mut HashSet<String>> {
        Some(&mut shell.new_task.options.without)
    }
    let ticks = (repos.len() > 1)
        .then(|| repo_choice::choices("new-repo", &repos, &st.without, without, cx));
    let place = div()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(field("ui.launch.mode", modes(st, cx)))
        .children(ticks.map(|ticks| field("ui.launch.repos", ticks)));
    view.child(engine).child(place)
}
