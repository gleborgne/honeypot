//! The safety mode of an agent: one choice over the permission rules of the form.

use gpui_kit::*;

use super::form::AgentForm;
use crate::app::Shell;
use honeypot_client::config::PERMISSION_CATEGORIES;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, PermissionChoice};
use honeypot_view::safety_mode::{SAFETY_MODES, SafetyMode};

impl AgentForm {
    /// Fills the five rules with those of `mode`. The patterns typed stay in their fields, in
    /// case the person comes back to them before saving.
    fn set_safety_mode(&mut self, mode: SafetyMode) {
        let policy = mode.policy();
        for (category, (choice, _)) in PERMISSION_CATEGORIES.iter().zip(&mut self.permissions) {
            *choice = PermissionChoice::of(draft::policy_rule(&policy, category)).0;
        }
    }
}

fn mode_icon(mode: SafetyMode) -> AppIcon {
    match mode {
        SafetyMode::AskFirst => AppIcon::HumanGate,
        SafetyMode::AcceptEdits => AppIcon::FileWrite,
        SafetyMode::Autonomous => AppIcon::Shield,
        SafetyMode::FullAccess => AppIcon::Failure,
    }
}

/// The four modes, one row each, and a line when the rules match none of them.
pub(super) fn safety_modes(form: &AgentForm, cx: &mut Context<Shell>) -> Div {
    let current = SafetyMode::of(&form.def(cx).permissions);
    let mut rows = div().flex().flex_col().gap_1p5();
    for mode in SAFETY_MODES {
        rows = rows.child(mode_row(mode, current == Some(mode)).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    f.set_safety_mode(mode);
                }
                cx.notify();
            },
        )));
    }
    if current.is_none() {
        rows = rows.child(muted(tr("ui.catalog.safety.custom")));
    }
    rows
}

fn mode_row(mode: SafetyMode, selected: bool) -> Stateful<Div> {
    let title = tr(mode.title_key());
    let color = match mode {
        SafetyMode::FullAccess => theme::DANGER,
        _ => theme::TEXT,
    };
    let row = focusable(div().id(mode.title_key()))
        .flex()
        .items_start()
        .gap_3()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .border_1()
        .cursor_pointer()
        .role(Role::RadioButton)
        .aria_label(title.clone())
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon_colored(mode_icon(mode), ICON_SMALL, color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(color))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr(mode.hint_key())),
                ),
        );
    if selected {
        row.bg(c(theme::SURFACE_MUTED))
            .border_color(c(theme::TEXT))
            .child(
                div()
                    .flex_none()
                    .pt(px(2.))
                    .child(icon(AppIcon::Check, ICON_SMALL)),
            )
    } else {
        row.border_color(c(theme::BORDER))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}
