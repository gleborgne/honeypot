//! What a launch will do, under every form that starts a run (spec §7 "Before launch"): one line
//! that unfolds into the steps, then what cannot work, what makes the run wait, and the choice to
//! end it at the last review. The words and the rules are in [`honeypot_view::launch_checks`].

mod branch_menu;
mod remote;
mod start;

pub use branch_menu::demo as demo_branches;
pub use start::{Start, may_start};

use gpui_kit::*;
use honeypot_core::{ExecutionStatus, LaunchEnd, MachineId, ProjectId, TaskId};

use crate::app::Shell;
use crate::screens::pickers::Place;
use crate::screens::{gauge, launch, prepare};
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones;
use honeypot_view::code_start;
use honeypot_view::launch_checks::{self as checks, Gate, StepRow};
use honeypot_view::viewmodel;

/// Highest the list of steps gets before it scrolls.
const STEPS_HEIGHT: f32 = 220.;

/// A launch being prepared: the form, its task when it exists, and what is chosen there.
#[derive(Clone, PartialEq)]
pub struct Subject {
    place: Place,
    task: Option<TaskId>,
    /// `None`: this computer.
    machine: Option<MachineId>,
    question: LaunchQuestion,
}

impl Subject {
    /// `None` while there is no project or nobody to do the work.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        place: Place,
        task: Option<&TaskId>,
        machine: Option<MachineId>,
        projects: &[ProjectId],
        orchestration: Option<&str>,
        harness: Option<honeypot_core::HarnessKind>,
        mode: WorkMode,
        repos: Vec<String>,
    ) -> Option<Self> {
        let orchestration = orchestration.filter(|o| !o.is_empty())?.to_owned();
        (!projects.is_empty()).then(|| Self {
            place,
            task: task.cloned(),
            machine,
            question: LaunchQuestion {
                harness,
                projects: projects.to_vec(),
                orchestration,
                mode,
                repos,
            },
        })
    }

    fn id(&self, part: &str) -> SharedString {
        format!("checks-{:?}-{part}", self.place).into()
    }
}

#[derive(Default)]
pub struct ChecksState {
    /// The form whose steps are unfolded.
    open: Option<Place>,
    /// The end the human said yes to, for this launch and no other.
    accepted: Option<(Subject, LaunchEnd)>,
    /// What the human chose of the code an agent of another machine starts from.
    code: code_start::Kept<start::About>,
    /// The online repositories are being asked again.
    asking: bool,
}

/// What was chosen of the code of a launch that is on its way.
pub struct KeptCode(code_start::Kept<start::About>);

impl ChecksState {
    /// The launch went through: the next one asks again.
    pub fn done(&mut self) {
        self.accepted = None;
        self.code = code_start::Kept::default();
    }

    /// The new task exists and its launch leaves: the choices go with it, no other form sees
    /// them. They are for the launch dialog, if it did not start.
    pub fn leave_with(&mut self, task: &TaskId) -> KeptCode {
        self.accepted = None;
        let mut code = std::mem::take(&mut self.code);
        code.move_to(|about| start::About {
            place: Place::Launch,
            task: Some(task.clone()),
            ..about
        });
        KeptCode(code)
    }

    /// The launch did not start: the launch dialog goes on with the same choices.
    pub fn go_on_with(&mut self, code: KeptCode) {
        self.accepted = None;
        self.code = code.0;
    }
}

/// Use the same preview for the explanation and the button. The service checks
/// the launch again, so a preview that is not available yet leaves it open.
fn check(shell: &Shell, subject: &Subject) -> (ClientResult<LaunchPreview>, Gate) {
    let side = shell.store.side(subject.machine.as_ref());
    let preview = side.client.launch_preview(&subject.question);
    let accepted = shell.checks.accepted.as_ref();
    let end = accepted.filter(|(for_, _)| for_ == subject).map(|(_, e)| e);
    let gate = match &preview {
        Ok(preview) => checks::gate(preview, end),
        Err(_) => Gate::Open(None),
    };
    (preview, gate)
}

/// The line, what is under it, and whether the checks allow launching.
pub fn view(
    shell: &Shell,
    subject: Option<&Subject>,
    cx: &mut Context<Shell>,
) -> (Option<Div>, bool) {
    let Some(subject) = subject else {
        return (None, true);
    };
    let (preview, gate) = check(shell, subject);
    let allowed = start::with_gate(shell, Some(subject), gate.clone()).is_some();
    let view = div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(theme::text_secondary());
    let preview = match preview {
        Ok(preview) => preview,
        Err(ClientError::Loading) => {
            return (
                Some(view.child(muted(tr("ui.launch_checks.loading")))),
                allowed,
            );
        }
        Err(error) => {
            let text = error.to_string().into();
            return (
                Some(view.child(line(AppIcon::CircleAlert, theme::DANGER, text))),
                allowed,
            );
        }
    };
    let end = match &gate {
        Gate::Open(end) => end.as_ref(),
        Gate::Closed(_) => None,
    };
    let open = shell.checks.open == Some(subject.place);
    // What needs a decision comes first: the unfolded steps would push it out of a low window.
    let view = match &gate {
        Gate::Closed(offer) => view.child(blocked(subject, &preview, offer.as_ref(), cx)),
        Gate::Open(Some(end)) => view.child(shortened(subject, end, cx)),
        Gate::Open(None) => view,
    };
    let view = view
        .child(head(
            subject,
            checks::effects(&preview.steps, end),
            open,
            cx,
        ))
        // On a page and in a dialog: it paints its veil itself.
        .child(zones::unfolding(
            subject.id("steps-unfold"),
            theme::SURFACE,
            open.then(|| steps(subject, checks::step_rows(&preview, end))),
        ));
    let accounts = &shell.store.side(subject.machine.as_ref()).accounts;
    let paused = checks::paused(&preview, accounts);
    // These two know the task to plan, and what is chosen for it.
    let later: Option<gauge::Later> = match subject.place {
        Place::Launch => Some(launch::later),
        Place::Prepare => Some(prepare::later),
        _ => None,
    };
    let later = later.filter(|_| allowed);
    let levels = gauge::launch_lines(accounts, &preview, later, cx);
    let before = remote::before(shell, subject, &preview, cx);
    (
        Some(
            view.children(before)
                .children(in_place(&preview, subject.question.mode))
                .children(
                    paused.map(|text| {
                        line(AppIcon::StateWaitingSlot, theme::TEXT_SUBTLE, text.into())
                    }),
                )
                .children(levels),
        ),
        allowed,
    )
}

fn head(subject: &Subject, effects: String, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let place = subject.place;
    let sign = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let name = format!("{} : {effects}", tr("ui.launch_checks.title"));
    focusable(
        div()
            .id(subject.id("head"))
            .flex()
            .items_center()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .rounded(theme::radius_small())
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(open),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        let open = &mut shell.checks.open;
        *open = (*open != Some(place)).then_some(place);
        cx.notify();
    }))
    .child(icon(sign, ICON_SMALL))
    .child(div().flex_1().min_w_0().child(effects))
}

fn steps(subject: &Subject, rows: Vec<StepRow>) -> Stateful<Div> {
    div()
        .id(subject.id("steps"))
        .flex()
        .flex_col()
        .gap_1()
        .max_h(px(STEPS_HEIGHT))
        .overflow_y_scroll()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_SOFT))
        .children(rows.into_iter().map(step))
}

fn step(row: StepRow) -> Div {
    let state = match (row.left_out, row.fails) {
        (true, _) => Some((tr("ui.launch_checks.step.left_out"), theme::TEXT_SUBTLE)),
        (false, true) => Some((tr("ui.launch_checks.step.fails"), theme::DANGER)),
        (false, false) => None,
    };
    let what = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_color(c(theme::TEXT_SUBTLE))
        .child(row.what);
    let name = div()
        .flex_none()
        .max_w(relative(0.5))
        .truncate()
        .font_family(theme::mono())
        .child(row.name);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .pl(px(16. * row.depth as f32))
        .child(icon_colored(row.icon, ICON_SMALL, theme::TEXT_SUBTLE))
        .child(if row.left_out {
            name.text_color(c(theme::TEXT_SUBTLE)).line_through()
        } else {
            name
        })
        .child(if row.code {
            what.font_family(theme::mono())
        } else {
            what
        })
        .children(state.map(|(text, color)| div().flex_none().text_color(c(color)).child(text)))
}

fn boxed() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .px_3()
        .py(px(10.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
}

/// Each step that cannot succeed, what to do about it, and the shorter run when there is one.
fn blocked(
    subject: &Subject,
    preview: &LaunchPreview,
    offer: Option<&LaunchEnd>,
    cx: &mut Context<Shell>,
) -> Div {
    let problems = preview.problems.iter().map(|problem| {
        let mut at = problem.step.clone();
        if !problem.repo.is_empty() {
            at = format!("{at} · {}", problem.repo);
        }
        div()
            .flex()
            .flex_wrap()
            .gap_x_2()
            .pl(px(ICON_SMALL + 8.))
            .child(div().font_family(theme::mono()).child(at))
            .child(
                div()
                    .min_w_0()
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(problem.reason()),
            )
    });
    let hint = match subject.task {
        Some(_) => "ui.launch_checks.blocked_hint",
        None => "ui.launch_checks.blocked_hint_draft",
    };
    let shorter = match offer {
        Some(end) => {
            let (kept, end_) = (subject.clone(), end.clone());
            let accept = button(
                subject.id("accept"),
                tr("ui.launch_checks.end.accept"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.checks.accepted = Some((kept.clone(), end_.clone()));
                cx.notify();
            }));
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(end_text("ui.launch_checks.end.offer", end)),
                )
                .child(accept.flex_none())
        }
        None => div().child(tr("ui.launch_checks.none")),
    };
    boxed()
        .child(
            line(
                AppIcon::CircleAlert,
                theme::DANGER,
                tr("ui.launch_checks.blocked"),
            )
            .font_weight(FontWeight::MEDIUM),
        )
        .child(div().flex().flex_col().gap_1().children(problems))
        .child(tr(hint))
        .child(shorter)
}

fn end_text(key: &str, end: &LaunchEnd) -> SharedString {
    trf(
        key,
        &[("at", end.at.clone()), ("steps", checks::left_out(end))],
    )
}

/// The end the human accepted, and how to take it back.
fn shortened(subject: &Subject, end: &LaunchEnd, cx: &mut Context<Shell>) -> Div {
    let undo = button(
        subject.id("undo"),
        tr("ui.launch_checks.end.undo"),
        BtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.checks.accepted = None;
        cx.notify();
    }));
    boxed().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(AppIcon::HumanGate, ICON_SMALL))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(end_text("ui.launch_checks.end.accepted", end)),
            )
            .child(undo.flex_none()),
    )
}

/// On the current branch: which one in each repository, and that the human's edits mix in.
fn in_place(preview: &LaunchPreview, mode: WorkMode) -> Option<Div> {
    let branches = checks::branches(preview, mode);
    (!branches.is_empty()).then(|| {
        let mut row = div().flex().flex_wrap().gap_x_3();
        for (repo, branch) in branches {
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .font_family(theme::mono())
                    .child(repo)
                    .child(icon_colored(
                        AppIcon::Branch,
                        ICON_SMALL,
                        theme::TEXT_SUBTLE,
                    ))
                    .child(branch),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(row)
            .child(muted(tr("ui.launch_checks.in_place_hint")))
    })
}

fn line(mark: AppIcon, color: theme::Color, text: SharedString) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .text_color(c(color))
        .child(div().flex_none().pt(px(3.)).child(icon(mark, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(text))
}

/// "Waits for the end of Export CSV": why a task cannot start yet. Not a fault of the recipe.
pub fn waits_for(shell: &Shell, task: &BoardTask) -> Option<SharedString> {
    if !task.blocked {
        return None;
    }
    let names: Vec<String> = task
        .depends_on
        .iter()
        .filter_map(|id| shell.store.board_task(id))
        .filter(|t| t.status != Some(ExecutionStatus::Succeeded) && t.closed_at.is_none())
        .map(|t| t.title.clone())
        .collect();
    Some(trf(
        "ui.calm.sheet.blocked_by",
        &[("task", names.join(", "))],
    ))
}

/// What else holds or plans the start of a task, said in the launch dialog.
pub fn start_notes(shell: &Shell, task: &BoardTask) -> Vec<Div> {
    let planned = task.scheduled.as_ref().map(|planned| {
        let when = viewmodel::scheduled_when(planned.at);
        let text = trf("ui.launch_checks.planned", &[("when", when)]);
        line(AppIcon::Schedule, theme::TEXT_SUBTLE, text)
    });
    let waits = waits_for(shell, task)
        .map(|text| line(AppIcon::StateWaitingSlot, theme::TEXT_SUBTLE, text));
    let notes = waits.into_iter().chain(planned);
    notes
        .map(|note| note.text_size(theme::text_secondary()))
        .collect()
}
