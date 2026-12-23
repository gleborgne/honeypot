//! What "Always allow" remembered for an agent, in every project. Taking a rule out is an edit
//! of the form like the others: Save writes it.
//! Those of a whole project are in `project_learned.rs`.

use gpui_kit::*;
use honeypot_config::writer::revoke_rule;

use super::form::AgentForm;
use crate::app::Shell;
use crate::screens::catalog_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::catalog_draft::{self as draft, LearnedRule};

/// `None` when the file holds no learned rule.
pub(super) fn learned_section(form: &AgentForm, cx: &mut Context<Shell>) -> Option<Div> {
    if form.base.learned_permissions.is_empty() {
        return None;
    }
    let mut rows = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(muted(tr("ui.catalog.agent.learned_hint")));
    let rules = draft::learned_rules(&form.learned);
    if rules.is_empty() {
        rows = rows.child(muted(tr("ui.project.learned_none")));
    }
    for (ix, rule) in rules.into_iter().enumerate() {
        rows = rows.child(rule_row(ix, rule, cx));
    }
    Some(form_section(tr("ui.project.learned"), rows))
}

fn rule_row(ix: usize, rule: LearnedRule, cx: &mut Context<Shell>) -> Div {
    let what = match &rule.pattern {
        Some(pattern) => div()
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_LOG))
            .child(pattern.clone()),
        None => div()
            .text_size(px(theme::TEXT_SECONDARY))
            .child(tr(rule.choice.key())),
    };
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(
            div()
                .w(px(190.))
                .flex_none()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(draft::category_key(rule.category))),
        )
        .child(div().flex_1().min_w_0().child(what))
        .child(
            icon_button(
                SharedString::from(format!("agent-learned-revoke-{ix}")),
                AppIcon::Trash,
                tr("ui.project.revoke"),
                IconBtnKind::Danger,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(f) = this.agents.doc.as_mut().and_then(|d| d.form.as_mut()) {
                    revoke_rule(&mut f.learned, rule.category, rule.pattern.as_deref());
                }
                cx.notify();
            })),
        )
}
