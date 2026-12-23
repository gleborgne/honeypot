//! The dialog frame, and the "new" and "delete" dialogs.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use honeypot_core::ProjectId;

use super::labels::{location_label, used_by_name};
use crate::app::Shell;
use honeypot_client::config::UsedBy;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// A centered dialog over the screen.
pub fn dialog(id: &'static str, width: f32, panel: Div) -> AnyElement {
    modal(id, modal_panel(width).child(panel))
}

/// The title row of a dialog with its "close" icon button; `on_close` runs unless `busy`.
pub fn dialog_header(
    id: &'static str,
    title: impl Into<SharedString>,
    busy: bool,
    on_close: fn(&mut Shell),
    cx: &mut Context<Shell>,
) -> Div {
    let close = dialog_close(id, !busy);
    let close = if busy {
        close
    } else {
        close.on_click(cx.listener(move |this, _, _, cx| {
            on_close(this);
            cx.notify();
        }))
    };
    dialog_title(title, close)
}

// ---------------------------------------------------------------- new and delete dialogs

/// Where the new file comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewSource {
    Template(String),
    /// A copy of this file (seen from the current project).
    Copy(String),
}

/// "New agent" / "New orchestration".
pub struct NewDialog {
    pub name: Entity<InputState>,
    pub source: NewSource,
    /// Where the file is written: the root folder, or the current project.
    pub location: Option<ProjectId>,
    /// Agent of the orchestration template's steps.
    pub agent: Option<String>,
    pub error: Option<String>,
    pub busy: bool,
}

impl NewDialog {
    pub fn new(
        source: NewSource,
        location: Option<ProjectId>,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        cx.subscribe_in(
            &name,
            window,
            |_: &mut Shell,
             _,
             event: &gpui_kit::component::input::InputEvent,
             _,
             cx: &mut Context<Shell>| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        Self {
            name,
            source,
            location,
            agent: None,
            error: None,
            busy: false,
        }
    }

    pub fn name_value(&self, cx: &App) -> String {
        self.name.read(cx).value().trim().to_owned()
    }

    /// Why the name cannot be used, in words (`None`: it can).
    pub fn name_problem(&self, taken: &[(Option<ProjectId>, String)], cx: &App) -> Option<String> {
        let name = self.name_value(cx);
        if name.is_empty() {
            return Some(tr("ui.catalog.new.name_required").to_string());
        }
        if !honeypot_view::catalog_draft::is_valid_name(&name) {
            return Some(tr("ui.catalog.new.name_invalid").to_string());
        }
        if taken
            .iter()
            .any(|(loc, n)| *n == name && *loc == self.location)
        {
            return Some(
                trf(
                    "ui.catalog.new.name_taken",
                    &[(
                        "location",
                        location_label(self.location.as_ref()).to_string(),
                    )],
                )
                .to_string(),
            );
        }
        None
    }
}

/// The name input of the "new" dialog, red when the name is refused.
pub fn name_input(dialog: &NewDialog, problem: Option<&String>) -> Div {
    let mut wrap = div().child(Input::new(&dialog.name));
    if problem.is_some() {
        wrap = wrap
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::DANGER));
    }
    wrap
}

/// "Delete this file?": what uses it, and the explicit acknowledgement before a forced delete.
pub struct DeleteDialog {
    pub name: String,
    /// Where the file lives.
    pub location: Option<ProjectId>,
    pub used_by: Vec<UsedBy>,
    /// "I understand that these files will no longer work".
    pub acknowledged: bool,
    pub busy: bool,
}

/// The body of the delete dialog (the screen adds its buttons).
pub fn delete_body(
    d: &DeleteDialog,
    title_key: &str,
    on_close: fn(&mut Shell),
    on_ack: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let header = dialog_header(
        "catalog-delete-close",
        trf(title_key, &[("name", d.name.clone())]),
        d.busy,
        on_close,
        cx,
    );
    let mut body = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(header)
        .child(div().child(trf(
            "ui.catalog.delete.explain",
            &[("location", location_label(d.location.as_ref()).to_string())],
        )));
    if d.used_by.is_empty() {
        body = body.child(muted(tr("ui.catalog.delete.unused")));
        return body;
    }
    let mut users = div().flex().flex_col().gap_1().pl_2();
    for u in &d.used_by {
        users = users.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon_colored(
                    AppIcon::Workflow,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .child(used_by_name(u)),
        );
    }
    let ack = d.acknowledged;
    body.child(
        div()
            .text_color(c(theme::DANGER))
            .font_weight(FontWeight::MEDIUM)
            .child(tr("ui.catalog.delete.in_use")),
    )
    .child(users)
    .child(
        div()
            .id("catalog-delete-ack")
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .role(Role::CheckBox)
            .on_click(cx.listener(move |this, _, window, cx| on_ack(this, window, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(16.))
                    .flex_none()
                    .rounded(theme::radius_tiny())
                    .border_1()
                    .border_color(c(if ack {
                        theme::DANGER
                    } else {
                        theme::BORDER_STRONG
                    }))
                    .bg(c(if ack { theme::DANGER } else { theme::SURFACE }))
                    .text_color(c(theme::SURFACE))
                    .children(ack.then(|| icon(AppIcon::CircleCheck, 12.))),
            )
            .child(tr("ui.catalog.delete.ack")),
    )
}
