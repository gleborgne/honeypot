//! How "Create and launch" starts the task: the model and the effort of the agent, where it works,
//! in which repos. Folded, the line still says what is chosen.

use std::collections::HashSet;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_config::single_agent;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::screens::agent_review;
use crate::screens::engine_fields::{ModelPlace, effort_field, model_field, offers};
use crate::screens::launch;
use crate::screens::launch_checks::{Start, Subject};
use crate::screens::pickers::Place;
use crate::screens::project_form::text_input;
use crate::screens::repo_choice;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme;
use honeypot_view::thread::{harness_title, session};

pub(super) struct Options {
    open: bool,
    /// The agent the model and the effort were read from; `None` with a recipe.
    agent: Option<Agent>,
    model: Entity<InputState>,
    effort: Option<String>,
    mode: WorkMode,
    /// Repos left out of the run.
    without: HashSet<String>,
    /// "Ask for a review at the end". `None`: as the last launch of the project.
    agent_review: Option<bool>,
}

/// What the file of an agent says.
#[derive(Clone, PartialEq)]
struct Agent {
    name: String,
    harness: String,
    engine: EngineChoice,
}

/// What a launch says of the engine: nothing when it is the one of the agent, whose file may
/// change before the run starts.
fn engine_of_launch(own: &EngineChoice, model: &str, effort: Option<&str>) -> Option<EngineChoice> {
    let model = model.trim();
    let wanted = EngineChoice {
        model: (!model.is_empty()).then(|| model.to_owned()),
        effort: effort.map(str::to_owned),
    };
    (wanted != *own).then_some(wanted)
}

impl Options {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let model = text_input(tr("ui.catalog.models.default"), window, cx);
        cx.subscribe_in(
            &model,
            window,
            |_: &mut Shell, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            open: false,
            agent: None,
            model,
            effort: None,
            mode: WorkMode::default(),
            without: HashSet::new(),
            agent_review: None,
        }
    }

    /// The next task starts from the settings of its agent.
    pub(super) fn reset(&mut self) {
        self.agent = None;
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
        let model = self.model.read(cx).value();
        let agent = self.agent.as_ref();
        LaunchOptions {
            points: vec![],
            orchestration,
            mode: self.mode,
            repos: launch::repos_kept(repos, &self.without),
            engine: agent.and_then(|a| engine_of_launch(&a.engine, &model, self.effort.as_deref())),
            end: start.end.clone(),
            code: start.code(),
            // What the box shows: read from its project by the caller.
            agent_review: None,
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
    let agent = launcher.and_then(single_agent).and_then(|name| {
        let agents = Place::NewTask
            .side(shell)
            .client
            .agents(scope.first())
            .ok()?;
        let agent = agents.into_iter().find(|a| a.name == name)?;
        Some(Agent {
            name: agent.name,
            harness: agent.harness,
            engine: EngineChoice {
                model: agent.model,
                effort: agent.effort,
            },
        })
    });
    let repos = launch::repos_of(Place::NewTask.side(shell), scope);
    let st = &mut shell.new_task.options;
    // Another project: a repo left out must not leave the run without any.
    st.without.retain(|repo| repos.contains(repo));
    if !repos.is_empty() && st.without.len() >= repos.len() {
        st.without.clear();
    }
    if st.agent == agent {
        return;
    }
    let engine = agent.as_ref().map(|a| a.engine.clone()).unwrap_or_default();
    st.agent = agent;
    st.effort = engine.effort;
    let model = engine.model.unwrap_or_default();
    st.model
        .update(cx, |input, cx| input.set_value(model, window, cx));
}

/// A model chosen in the list. An effort it does not offer goes back to the default.
fn set_model(shell: &mut Shell, model: String, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.new_task.options;
    let harness = st.agent.as_ref().map_or("", |a| a.harness.as_str());
    if !offers(harness, &model, st.effort.as_deref()) {
        st.effort = None;
    }
    st.model
        .update(cx, |input, cx| input.set_value(model, window, cx));
}

fn mode_key(mode: WorkMode) -> &'static str {
    match mode {
        WorkMode::Worktree => "ui.mode.worktree",
        WorkMode::CurrentBranch => "ui.mode.current_branch",
    }
}

/// "Claude Code · Claude Opus 5.6 · high effort · Separate worktree · 1 repo".
fn summary(st: &Options, repos: &[String], cx: &App) -> String {
    let mut said = Vec::new();
    if let Some(agent) = &st.agent {
        said.push(harness_title(&agent.harness));
        let model = st.model.read(cx).value();
        said.push(match model.trim() {
            "" => tr("ui.new.options.default_model").to_string(),
            model => model.to_owned(),
        });
        said.extend(st.effort.as_deref().map(session::effort_line));
    }
    said.push(tr(mode_key(st.mode)).to_string());
    if repos.len() > 1 {
        let kept = repos.len() - st.without.len();
        said.push(trn("ui.new.options.repos", kept).to_string());
    }
    said.join(" · ")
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

fn engine(shell: &Shell, agent: &Agent, cx: &mut Context<Shell>) -> Div {
    let st = &shell.new_task.options;
    let place = ModelPlace::NewTask;
    let harness = agent.harness.as_str();
    let models = model_field(place, harness, &st.model, shell.open_menu, set_model, cx);
    let model = st.model.read(cx).value();
    let efforts = effort_field(
        "new-effort",
        harness,
        model.trim(),
        st.effort.as_deref(),
        false,
        |shell, effort, _, cx| {
            shell.new_task.options.effort = effort;
            cx.notify();
        },
        cx,
    );
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(field("ui.agents.model", models))
                .child(field("ui.agents.effort", efforts)),
        )
        .child(muted(tr("ui.new.options.engine_hint")))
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

/// The line that says how the task starts, and the choices under it once unfolded.
pub(super) fn section(shell: &Shell, scope: &[ProjectId], cx: &mut Context<Shell>) -> Div {
    let st = &shell.new_task.options;
    let repos = launch::repos_of(Place::NewTask.side(shell), scope);
    let sign = if st.open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let head = focusable(
        div()
            .id("new-options")
            .flex()
            .items_center()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .rounded(theme::radius_small())
            .role(Role::Button)
            .aria_label(tr("ui.new.options"))
            .aria_expanded(st.open),
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.new_task.options.open = !this.new_task.options.open;
        cx.notify();
    }))
    .child(icon(sign, ICON_SMALL))
    .child(
        div()
            .flex_none()
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.new.options")),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .truncate()
            .child(muted(summary(st, &repos, cx))),
    );
    let view = div().flex().flex_col().gap_3().child(head);
    if !st.open {
        return view;
    }
    let engine = match &st.agent {
        Some(agent) => engine(shell, agent, cx),
        None => muted(tr("ui.new.options.recipe")),
    };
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

#[cfg(test)]
mod tests {
    use super::{EngineChoice, engine_of_launch};

    #[test]
    fn a_launch_names_the_engine_only_when_it_is_another_one() {
        let engine = |model: Option<&str>, effort: Option<&str>| EngineChoice {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
        };
        let own = engine(Some("sonnet"), Some("high"));
        assert_eq!(engine_of_launch(&own, " sonnet ", Some("high")), None);
        assert_eq!(
            engine_of_launch(&own, "opus", Some("high")),
            Some(engine(Some("opus"), Some("high")))
        );
        // The default of the harness is a choice too.
        assert_eq!(engine_of_launch(&own, "", None), Some(engine(None, None)));
    }
}
