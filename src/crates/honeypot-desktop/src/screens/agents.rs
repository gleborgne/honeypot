//! Agents: read-only list and detail of the agent definitions. They are edited as YAML in the
//! user's own editor ("Open in my editor"), then read again ("Reload").

use gpui_kit::*;
use honeypot_core::ProjectId;

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, TagKind};

#[derive(Default)]
pub struct AgentsState {
    list: Vec<AgentDetail>,
    selected: usize,
}

impl AgentsState {
    /// Loads the agents visible from the project filter (all root agents without one).
    pub fn load(&mut self, project: Option<&ProjectId>, store: &mut Store) {
        let result = store.client.agents(project);
        self.list = store.keep(result).unwrap_or_default();
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
    }
}

fn list_or_none(items: &[String]) -> String {
    if items.is_empty() {
        tr("ui.agents.none").to_string()
    } else {
        items.join(", ")
    }
}

/// A label and its value, on one line.
fn field(label: SharedString, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .gap_3()
        .child(
            div()
                .w(px(170.))
                .flex_none()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value.into()))
}

fn detail(agent: &AgentDetail, cx: &mut Context<Shell>) -> AnyElement {
    let file = agent.file.clone();
    let mut page = div()
        .id("agent-detail")
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_4()
        .p_6()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().child(page_title(agent.name.clone())))
                .child(
                    icon_button(
                        "agent-open",
                        AppIcon::EditFile,
                        tr("ui.agents.open_editor"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(reason) = crate::editor::open(&file) {
                            this.store.error = Some(reason);
                        }
                        cx.notify();
                    })),
                )
                .child(
                    icon_button(
                        "agent-reload",
                        AppIcon::Refresh,
                        tr("ui.icons.reload_agents"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.call(
                            window,
                            cx,
                            |client| client.reload_catalog(),
                            |_, _, _, _| {},
                        );
                    })),
                ),
        )
        .child(muted(tr("ui.agents.read_only")));
    if !agent.diagnostics.is_empty() {
        let mut problems = div().flex().flex_col().gap_1();
        for message in &agent.diagnostics {
            problems = problems.child(div().text_color(c(theme::DANGER)).child(message.clone()));
        }
        page = page
            .child(section_label(tr("ui.agents.diagnostics")))
            .child(problems);
    }
    if !agent.unsupported.is_empty() {
        page = page.child(tag(
            trf(
                "ui.agents.unsupported",
                &[("fields", agent.unsupported.join(", "))],
            ),
            TagKind::Wait,
        ));
    }
    page.child(agent_fields(agent)).into_any_element()
}

/// Every field of one agent, read-only. An edit form can replace it in an "edit" mode.
fn agent_fields(agent: &AgentDetail) -> Div {
    let none = || tr("ui.agents.none");
    let mut permissions = div().flex().flex_col().gap_1();
    for (action, rule) in &agent.permissions {
        permissions = permissions.child(field(action.clone().into(), rule.clone()));
    }
    if agent.permissions.is_empty() {
        permissions = permissions.child(muted(none()));
    }
    let mut mcp = div().flex().flex_col().gap_1();
    for server in &agent.mcp_servers {
        mcp = mcp.child(field(
            server.name.clone().into(),
            format!("{} · {}", server.transport, server.target),
        ));
    }
    if agent.mcp_servers.is_empty() {
        mcp = mcp.child(muted(none()));
    }
    let tools_allow = match &agent.tools_allow {
        Some(tools) => list_or_none(tools),
        None => tr("ui.agents.harness_default").to_string(),
    };
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(card().p_4().flex().flex_col().gap_1p5().children([
            field(tr("ui.agents.harness"), agent.harness.clone()),
            field(
                tr("ui.agents.model"),
                agent.model.clone().unwrap_or_else(|| none().to_string()),
            ),
            field(
                tr("ui.agents.effort"),
                agent.effort.clone().unwrap_or_else(|| none().to_string()),
            ),
            field(
                tr("ui.agents.user_settings"),
                tr(if agent.user_settings {
                    "ui.common.on"
                } else {
                    "ui.common.off"
                }),
            ),
            field(tr("ui.agents.tools_allow"), tools_allow),
            field(tr("ui.agents.tools_deny"), list_or_none(&agent.tools_deny)),
            field(tr("ui.agents.skills"), list_or_none(&agent.skills)),
            field(
                tr("ui.agents.fallback"),
                agent.fallback.clone().unwrap_or_else(|| none().to_string()),
            ),
        ]))
        .child(section_label(tr("ui.agents.permissions")))
        .child(permissions)
        .child(section_label(tr("ui.agents.mcp_servers")))
        .child(mcp)
        .child(section_label(tr("ui.agents.instructions")))
        .child(if agent.instructions.is_empty() {
            muted(none())
        } else {
            mono_block(agent.instructions.clone())
        })
        .child(section_label(tr("ui.agents.yaml")))
        .child(muted(agent.file.clone()))
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.agents;
    let mut list = div()
        .id("agents-list")
        .flex()
        .flex_col()
        .gap_1()
        .w(px(290.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    list = list.child(
        div()
            .px_2()
            .pb_1()
            .child(section_label(trn("ui.agents.count", st.list.len()))),
    );
    for (ix, agent) in st.list.iter().enumerate() {
        let model = agent.model.clone().unwrap_or_default();
        let mut row = div()
            .id(format!("agent-{ix}"))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py(px(7.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.agents.selected = ix;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon_colored(AppIcon::Agent, ICON, theme::TEXT_SUBTLE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .child(agent.name.clone()),
                    )
                    .child(tag(tr(viewmodel::scope_key(agent.scope)), TagKind::Info)),
            )
            .child(
                div()
                    .pl(px(24.))
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(format!("{} · {model}", agent.harness)),
            );
        if ix == st.selected {
            row = row
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER));
        }
        list = list.child(row);
    }
    let body = match st.list.get(st.selected) {
        None => empty_state_icon(AppIcon::Agent, tr("ui.agents.empty")).into_any_element(),
        Some(agent) => detail(&agent.clone(), cx),
    };
    div()
        .size_full()
        .flex()
        .child(list)
        .child(body)
        .into_any_element()
}
