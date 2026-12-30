//! Configuration → Team: the model of each role, when several agents work on a task or when one
//! reviews the work of another. Each choice is saved at once.

use gpui_kit::*;
use honeypot_core::TeamRole;
use honeypot_core::roles::RoleModel;

use crate::app::Shell;
use crate::screens::menu_keys::MenuFocus;
use crate::screens::pickers::{self, Menu};
use honeypot_client::{ClientError, RolesView};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::roles::{Picked, RoleQueue, RoleRow, RolesPage as Words, roles_page};

const PAGE_WIDTH: f32 = 960.;
/// The name of the role, then its model; what is said of the choice takes the rest.
const NAME: f32 = 230.;
const FIELD: f32 = 220.;
const ROW: f32 = 68.;

/// What the service said of the roles.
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
    /// The keyboard in the list of each role.
    menus: [(TeamRole, MenuFocus); 4],
}

impl RolesPage {
    pub fn new(cx: &App) -> Self {
        Self {
            view: None,
            unknown: false,
            queue: RoleQueue::default(),
            saved: false,
            failed: None,
            menus: TeamRole::ALL.map(|role| (role, MenuFocus::new(cx))),
        }
    }

    fn menu(&self, role: TeamRole) -> &MenuFocus {
        let found = self.menus.iter().find(|(of, _)| *of == role);
        &found.unwrap_or(&self.menus[0]).1
    }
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
    shell.open_menu = None;
    let button = shell.roles.menu(role).button.clone();
    window.focus(&button, cx);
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
    let mut head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(page_title(tr("ui.roles.title")));
    if state.saved {
        head = head.child(
            div()
                .id("roles-saved")
                .role(Role::Status)
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(theme::text_secondary())
                .text_color(c(theme::SUCCESS))
                .child(icon(AppIcon::CircleCheck, ICON_SMALL))
                .child(tr("ui.roles.saved")),
        );
    }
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
    let page = div()
        .flex()
        .flex_none()
        .flex_col()
        .gap_5()
        .w_full()
        .max_w(px(PAGE_WIDTH + 48.))
        .p_6()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(head)
                .child(muted(tr("ui.roles.lead"))),
        )
        .children(failed)
        .children(body);
    div()
        .id("roles")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page)
        .into_any_element()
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
                        .px_5()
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
        .px_5()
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

/// The model of the role, and the list of the ones that suit it.
fn field(shell: &Shell, one: &RoleRow, cx: &mut Context<Shell>) -> Div {
    let role = one.role;
    let menu = Menu::Role(role);
    let open = shell.open_menu == Some(menu);
    let keys = shell.roles.menu(role).clone();
    let (id, list) = match role {
        TeamRole::Chief => ("role-chief", "role-chief-list"),
        TeamRole::Developer => ("role-developer", "role-developer-list"),
        TeamRole::Reviewer => ("role-reviewer", "role-reviewer-list"),
        TeamRole::SmallJobs => ("role-small-jobs", "role-small-jobs-list"),
    };
    let select = pickers::select(id, one.label.clone().into(), one.value.clone(), open)
        .w_full()
        .track_focus(&keys.button)
        .on_click(cx.listener(move |shell, _, window, cx| {
            pickers::toggle(shell, menu, cx);
            if shell.open_menu.is_some() {
                let first = shell.roles.menu(role).first.clone();
                window.focus(&first, cx);
            }
        }));
    let start = one.choices.iter().position(|choice| choice.chosen);
    let start = start.unwrap_or_default();
    let list = open.then(|| {
        let rows = one.choices.iter().enumerate().map(|(n, choice)| {
            let model = choice.model.clone();
            let row = pickers::menu_row(
                format!("{id}-{n}"),
                choice.name.clone(),
                String::new(),
                choice.chosen,
            );
            keys.row(n, start, row)
                .on_click(cx.listener(move |shell, _, window, cx| {
                    choose(shell, role, model.clone(), window, cx);
                }))
        });
        pickers::below(keys.list(pickers::menu_box(list).children(rows), cx), false)
    });
    div()
        .relative()
        .flex_none()
        .w(px(FIELD))
        .child(select)
        .children(list)
}
