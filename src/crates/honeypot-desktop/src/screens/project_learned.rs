//! The permissions HoneyPot learned ("Always allow" in the inbox): for the project, and for an
//! agent everywhere. Each rule can be revoked, after a confirmation.

use gpui_kit::*;

use crate::app::Shell;
use crate::client::config::{LearnedPermissions, LearnedRules, RevokeRule, RuleValue};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::icons::{IconName, disabled, icon, icon_button};
use crate::theme::{self, c};

#[derive(Default)]
pub struct LearnedState {
    pub data: Option<LearnedPermissions>,
    /// The rule whose revocation waits for a confirmation.
    pub confirm: Option<RevokeRule>,
    pub revoking: bool,
    pub error: Option<String>,
}

/// The name of a permission category in words.
pub fn category_label(category: &str) -> SharedString {
    match category {
        "edit_files" | "run_commands" | "network" | "delete_files" | "git_push" => {
            tr(&format!("ui.project.perm_cat.{category}"))
        }
        other => other.to_owned().into(),
    }
}

/// `(rule, what it allows)` for every rule of a set.
fn rows(rules: &LearnedRules, agent: Option<&str>) -> Vec<(RevokeRule, Option<String>)> {
    let mut out = Vec::new();
    for (category, value) in rules {
        match value {
            RuleValue::Mode(mode) => out.push((
                RevokeRule {
                    category: category.clone(),
                    pattern: None,
                    agent: agent.map(str::to_owned),
                },
                Some(mode.clone()).filter(|m| m != "allow"),
            )),
            RuleValue::Patterns(patterns) => {
                for p in patterns {
                    out.push((
                        RevokeRule {
                            category: category.clone(),
                            pattern: Some(p.clone()),
                            agent: agent.map(str::to_owned),
                        },
                        None,
                    ));
                }
            }
        }
    }
    out
}

fn revoke(shell: &mut Shell, rule: RevokeRule, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(project) = shell.project.clone() else {
        return;
    };
    shell.settings.learned.revoking = true;
    shell.settings.learned.error = None;
    cx.notify();
    shell.call(
        window,
        cx,
        move |client| {
            let result = client.revoke_learned(&project, &rule);
            let after = client.learned_permissions(&project).ok();
            Ok((result, after))
        },
        |shell, (result, after), _, cx| {
            let st = &mut shell.settings.learned;
            st.revoking = false;
            match result {
                Ok(config::WriteOutcome::Saved(_)) => {
                    st.confirm = None;
                    if after.is_some() {
                        st.data = after;
                    }
                }
                Ok(config::WriteOutcome::Conflict { .. }) => {
                    st.error = Some(tr("ui.project.learned_conflict").to_string());
                    if after.is_some() {
                        st.data = after;
                    }
                }
                Ok(config::WriteOutcome::Invalid(d)) => {
                    st.error = d.first().map(|d| d.message.clone());
                }
                Err(e) => st.error = Some(e.to_string()),
            }
            cx.notify();
        },
    );
}

fn rule_row(
    st: &LearnedState,
    ix: usize,
    rule: RevokeRule,
    note: Option<String>,
    cx: &mut Context<Shell>,
) -> Div {
    let confirming = st.confirm.as_ref() == Some(&rule);
    let what = match &rule.pattern {
        Some(p) => div()
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_LOG))
            .child(p.clone()),
        None => div()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(match note {
                Some(mode) => trf("ui.project.learned_mode", &[("mode", mode)]),
                None => tr("ui.project.learned_all"),
            }),
    };
    let mut row = div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py(px(6.))
        .rounded(theme::radius_small())
        .child(
            div()
                .w(px(170.))
                .flex_none()
                .text_size(px(theme::TEXT_SECONDARY))
                .child(category_label(&rule.category)),
        )
        .child(div().flex_1().min_w_0().child(what));
    if confirming {
        let go = rule.clone();
        let confirm = button(
            SharedString::from(format!("revoke-go-{ix}")),
            tr("ui.project.revoke_confirm"),
            BtnKind::Danger,
        );
        let confirm = if st.revoking {
            disabled(confirm)
        } else {
            confirm.on_click(cx.listener(move |this, _, window, cx| {
                revoke(this, go.clone(), window, cx)
            }))
        };
        row = row
            .bg(c(theme::DANGER_BG))
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::DANGER))
                    .child(tr("ui.project.revoke_question")),
            )
            .child(
                button(
                    SharedString::from(format!("revoke-cancel-{ix}")),
                    tr("ui.project.cancel"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.settings.learned.confirm = None;
                    cx.notify();
                })),
            )
            .child(confirm);
    } else {
        row = row.hover(|s| s.bg(c(theme::SURFACE_MUTED))).child(
            icon_button(
                SharedString::from(format!("revoke-{ix}")),
                IconName::Trash,
                tr("ui.project.revoke"),
                BtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.settings.learned.confirm = Some(rule.clone());
                this.settings.learned.error = None;
                cx.notify();
            })),
        );
    }
    row
}

fn group(title: SharedString, help: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .pt_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(help),
        )
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.settings.learned;
    let mut panel = card().p_4().gap_2().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon(IconName::ShieldCheck).text_color(c(theme::TEXT_SUBTLE)))
            .child(section_label(tr("ui.project.learned"))),
    );
    panel = panel.child(muted(tr("ui.project.learned_help")));
    let Some(data) = &st.data else {
        return panel.child(muted(tr("ui.project.loading")));
    };
    let mut ix = 0;
    let project_rows = rows(&data.project.rules, None);
    panel = panel.child(group(
        tr("ui.project.learned_project"),
        tr("ui.project.learned_project_help"),
    ));
    if project_rows.is_empty() {
        panel = panel.child(
            div()
                .px_3()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.project.learned_none")),
        );
    }
    for (rule, note) in project_rows {
        panel = panel.child(rule_row(st, ix, rule, note, cx));
        ix += 1;
    }
    let agents: Vec<_> = data
        .agents
        .iter()
        .filter(|a| !a.rules.is_empty())
        .collect();
    panel = panel.child(group(
        tr("ui.project.learned_agents"),
        tr("ui.project.learned_agents_help"),
    ));
    if agents.is_empty() {
        panel = panel.child(
            div()
                .px_3()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.project.learned_none")),
        );
    }
    for agent in agents {
        panel = panel.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .px_3()
                .pt_1()
                .text_size(px(theme::TEXT_SECONDARY))
                .font_weight(FontWeight::MEDIUM)
                .child(icon(IconName::Bot).size(px(14.)))
                .child(agent.name.clone()),
        );
        for (rule, note) in rows(&agent.rules, Some(&agent.name)) {
            panel = panel.child(rule_row(st, ix, rule, note, cx));
            ix += 1;
        }
    }
    if let Some(e) = &st.error {
        panel = panel.child(super::project_form::field_error(e.clone()));
    }
    panel
}
