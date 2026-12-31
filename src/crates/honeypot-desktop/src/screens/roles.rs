//! Configuration → Team: the model of each role, when several agents work on a task or when one
//! reviews the work of another. Each choice is saved at once.

use gpui_kit::*;
use honeypot_core::TeamRole;
use honeypot_core::roles::RoleModel;

use crate::app::Shell;
use crate::harness_models;
use crate::screens::engine_fields::offers;
use crate::screens::engine_picker::{self, Engine, Look, OfRole, Pick};
use crate::screens::pickers::Menu;
use crate::screens::{catalog_kit, config_page};
use honeypot_client::{ClientError, RolesView};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::roles::{Picked, RoleQueue, RoleRow, RolesPage as Words, roles_page};

/// The name of the role, then its model; what is said of the choice takes the rest.
const NAME: f32 = 230.;
const FIELD: f32 = 240.;
const ROW: f32 = 68.;

/// What the service said of the roles.
#[derive(Default)]
pub struct RolesPage {
    /// `None`: not read yet, or see `unknown`.
    view: Option<RolesView>,
    /// The service is older: it has no roles.
    unknown: bool,
    /// The choices made faster than they are kept.
    queue: RoleQueue,
    /// Every choice is kept.
    saved: bool,
    failed: Option<SharedString>,
}

pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.roles.saved = false;
    // What is on its way brings the roles too.
    if !shell.roles.queue.read() {
        return;
    }
    shell.roles.failed = None;
    shell.call(
        window,
        cx,
        |client| Ok(client.roles()),
        |shell, result, window, cx| {
            let page = &mut shell.roles;
            match result {
                Ok(view) => {
                    page.unknown = view.is_none();
                    page.view = view;
                }
                Err(error) => page.failed = Some(refused(error)),
            }
            if let Some(picked) = page.queue.finished() {
                page.failed = None;
                send(shell, picked, window, cx);
            }
            cx.notify();
        },
    );
    cx.notify();
}

fn choose(
    shell: &mut Shell,
    role: TeamRole,
    model: Option<RoleModel>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.roles.saved = false;
    shell.roles.failed = None;
    if let Some(picked) = shell.roles.queue.choose(role, model) {
        send(shell, picked, window, cx);
    }
    cx.notify();
}

/// Off the UI thread, then the choice made meanwhile. A refusal stays on the page until the human
/// chooses again.
fn send(shell: &mut Shell, (role, model): Picked, window: &mut Window, cx: &mut Context<Shell>) {
    shell.call(
        window,
        cx,
        move |client| Ok(client.choose_role(role, model.as_ref())),
        |shell, result, window, cx| {
            let page = &mut shell.roles;
            match result {
                Ok(view) => page.view = Some(view),
                Err(error) => page.failed = Some(refused(error)),
            }
            match page.queue.finished() {
                Some(picked) => send(shell, picked, window, cx),
                None => page.saved = page.failed.is_none(),
            }
            cx.notify();
        },
    );
}

fn refused(error: ClientError) -> SharedString {
    match error {
        ClientError::Loading => tr("ui.sent.no_reply"),
        error => error.to_string().into(),
    }
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let state = &shell.roles;
    let shown = state.view.as_ref().map(|view| state.queue.shown(view));
    let words = shown.as_ref().map(roles_page);
    let head = config_page::head(
        tr("ui.roles.title"),
        Some(tr("ui.roles.lead")),
        state.saved.then(catalog_kit::saved_note),
        None,
    );
    let failed = state.failed.clone().map(|why| {
        div()
            .id("roles-failed")
            .role(Role::Alert)
            .text_color(c(theme::DANGER))
            .child(why)
    });
    let body = match &words {
        Some(words) => Some(table(shell, words, cx)),
        None if state.unknown => Some(muted(tr("ui.roles.unknown"))),
        None => (state.queue.is_running()).then(|| muted(tr("ui.project.loading"))),
    };
    let page = config_page::page()
        .child(head)
        .children(failed)
        .children(body);
    config_page::scroller("roles", page)
}

fn table(shell: &Shell, words: &Words, cx: &mut Context<Shell>) -> Div {
    let rows = words.rows.iter().map(|one| row(shell, one, cx));
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            card()
                .w_full()
                .child(
                    div()
                        .px_4()
                        .pt_4()
                        .pb_3()
                        .child(section_label(words.heading.clone())),
                )
                .children(rows),
        )
        .child(muted(words.foot.clone()))
}

fn row(shell: &Shell, one: &RoleRow, cx: &mut Context<Shell>) -> Div {
    let name = div()
        .flex_none()
        .w(px(NAME))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(one.name.clone()),
        )
        .child(small().child(one.detail.clone()));
    let said = (one.fallback.iter())
        .map(|text| (text, true))
        .chain(one.recommended.iter().map(|text| (text, false)))
        .map(|(text, strong)| {
            let line = small().child(text.clone());
            if strong {
                line.text_color(c(theme::TEXT_STRONG_MUTED))
            } else {
                line
            }
        });
    div()
        .flex()
        .items_center()
        .gap_4()
        .min_h(px(ROW))
        .px_4()
        .py(px(10.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(name)
        .child(field(shell, one, cx))
        .child(div().flex_1().min_w_0().children(said))
}

fn small() -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
}

/// The model of the role, in the picker used everywhere else.
fn field(shell: &Shell, one: &RoleRow, cx: &mut Context<Shell>) -> Div {
    let role = one.role;
    let chosen = one.choice.as_ref();
    let harness = chosen.map(|choice| choice.harness);
    let harness = harness.or_else(|| one.harnesses.first().copied());
    let engine = Engine {
        id: match role {
            TeamRole::Chief => "role-chief",
            TeamRole::Developer => "role-developer",
            TeamRole::Reviewer => "role-reviewer",
            TeamRole::SmallJobs => "role-small-jobs",
        },
        menu: Menu::Role(role),
        look: Look::Field,
        harnesses: one.harnesses.iter().map(ToString::to_string).collect(),
        harness: harness.map(|h| h.to_string()).unwrap_or_default(),
        model: chosen.and_then(|c| c.model.clone()).unwrap_or_default(),
        effort: chosen.and_then(|c| c.effort.clone()),
        models: true,
        efforts: true,
        defaults: true,
        opens: None,
        of_role: Some(OfRole {
            label: one.label.clone().into(),
            as_agent: chosen.is_none(),
        }),
        busy: false,
    };
    let before = one.choice.clone();
    let pick = move |shell: &mut Shell, pick, window: &mut Window, cx: &mut Context<Shell>| {
        if let Some(model) = picked(before.as_ref(), pick) {
            choose(shell, role, model, window, cx);
        }
    };
    div()
        .flex_none()
        .w(px(FIELD))
        .child(engine_picker::picker(shell, engine, pick, cx))
}

/// What the role runs on after a choice. The effort stays when the new model has it. The outer
/// `None`: nothing changes.
fn picked(before: Option<&RoleModel>, pick: Pick) -> Option<Option<RoleModel>> {
    match pick {
        Pick::AsAgent => Some(None),
        Pick::Effort(effort) => Some(Some(RoleModel {
            effort,
            ..before?.clone()
        })),
        Pick::Model { harness, model } => {
            let effort = before.and_then(|b| b.effort.clone());
            let effort = effort.filter(|effort| offers(&harness, &model, Some(effort)));
            Some(Some(RoleModel {
                harness: harness_models::kind(&harness)?,
                model: (!model.is_empty()).then_some(model),
                effort,
            }))
        }
    }
}
