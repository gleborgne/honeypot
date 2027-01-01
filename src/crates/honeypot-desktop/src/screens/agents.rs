//! Agents: the list of the agent definitions seen from the project filter, and an editor for
//! one of them. The editor shows one file in two views, a form and the raw YAML, over one
//! draft: one Save, one unsaved-changes guard, one conflict flow (see `catalog_draft`).
//! New agents come from a template or a copy; names never change (copy, then delete).

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::catalog_kit::*;
use crate::app::Shell;
use honeypot_client::Scope;
use honeypot_client::config::AgentFile;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self};
use honeypot_view::viewmodel::TagKind;

mod detail;
mod form;
mod form_view;
mod learned;
mod new_delete;
mod opening;
mod safety;
mod saving;
mod views;

use detail::detail;
use form::AgentForm;
pub(in crate::screens) use new_delete::source_choice;
use new_delete::{delete_dialog, new_dialog, open_new};
use opening::request;
pub use opening::{load, open_named};
pub(in crate::screens) use views::name_problem;

#[derive(Default)]
pub struct AgentsState {
    list: Vec<AgentDetail>,
    /// The project filter the list was read for.
    seen_from: Option<Option<ProjectId>>,
    doc: Option<AgentDoc>,
    /// A file is being read.
    opening: bool,
    pending: Option<Pending>,
    new: Option<NewDialog>,
    delete: Option<DeleteDialog>,
    health: Vec<HarnessHealth>,
    health_asked: bool,
    /// Demo state of `--screen` (mock), applied once.
    demo: Option<String>,
    demo_taken: bool,
}

struct AgentDoc {
    doc: Doc,
    /// `None` while the text does not read as an agent: only the YAML view works.
    form: Option<AgentForm>,
    /// Fields the harness ignores (from the catalog).
    unsupported: Vec<String>,
}

impl AgentDoc {
    fn dirty(&self, cx: &App) -> bool {
        let text_changed = self.doc.text(cx) != self.doc.base_text;
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => text_changed || form.def(cx) != form.base,
            _ => text_changed,
        }
    }
}

fn source_of(item: AgentFile) -> DocSource {
    DocSource {
        name: item.name,
        location: item.project,
        scope: item.scope,
        path: item.path,
        hash: item.hash,
        text: item.text,
        used_by: item.used_by,
        tasks: item.tasks,
    }
}

// ---------------------------------------------------------------- render

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let dirty = shell.agents.doc.as_ref().is_some_and(|d| d.dirty(cx));
    let open_name = shell.agents.doc.as_ref().map(|d| d.doc.name.clone());
    let mut rows = Vec::new();
    for (ix, agent) in shell.agents.list.iter().enumerate() {
        let selected = open_name.as_deref() == Some(agent.name.as_str());
        let subtitle = match &agent.model {
            Some(model) => format!("{} · {model}", harness_label(&agent.harness)),
            None => harness_label(&agent.harness).to_string(),
        };
        let mut tags = Vec::new();
        if agent.scope == Scope::Project {
            tags.push(tag(tr("ui.scope.project"), TagKind::Info));
        }
        if !agent.diagnostics.is_empty() {
            tags.push(tag(tr("ui.orch.invalid"), TagKind::Bad));
        }
        let name = agent.name.clone();
        rows.push(
            list_row(
                SharedString::from(format!("agent-{ix}")),
                agent.name.clone(),
                subtitle,
                tags,
                selected,
                selected && dirty,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.agents.doc.as_ref().map(|d| &d.doc.name) != Some(&name) {
                    request(this, Pending::Open(name.clone()), window, cx);
                }
            }))
            .into_any_element(),
        );
    }
    let empty = shell.agents.list.is_empty().then(|| {
        div()
            .px_2()
            .py_3()
            .child(muted(tr("ui.agents.empty")))
            .into_any_element()
    });
    let list = list_column(
        "agents-list",
        trn("ui.agents.count", shell.agents.list.len()),
        tr("ui.catalog.agent.new"),
        |this, window, cx| request(this, Pending::New, window, cx),
        rows,
        empty,
        cx,
    );
    let body = match shell.agents.doc.is_some() {
        true => detail(shell, dirty, cx),
        false => page_scroller("agent-page", empty_page(shell, cx)),
    };
    // A calm line above the page when an agent's harness is not installed.
    let used: Vec<&str> = shell
        .agents
        .list
        .iter()
        .map(|a| a.harness.as_str())
        .collect();
    let body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .children(
            crate::screens::onboarding::harness_notice(&used)
                .map(|n| div().flex_none().px_6().pt_4().child(n)),
        )
        .child(div().flex_1().min_h_0().flex().child(body));
    // The first file comes by itself once it is read: only the next ones are chosen.
    let id = ("agent-open", usize::from(open_name.is_some()));
    let body = (shell.veils).turning(id, open_name, theme::BG, body);
    let page = div().relative().size_full().flex().child(list).child(body);
    page.into_any_element()
}

/// The "new" and "delete" dialogs, drawn over the whole window.
pub fn dialogs(shell: &mut Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.agents.delete.is_some() {
        return Some(delete_dialog(shell, cx));
    }
    let open = shell.agents.new.is_some();
    open.then(|| new_dialog(shell, cx))
}

/// No file open: nothing in the list yet, or a file being read.
fn empty_page(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let page = div().w_full().max_w(px(640.)).p_6().pt(px(80.));
    if shell.agents.opening || !shell.agents.list.is_empty() {
        return page.child(muted(tr("ui.catalog.loading")));
    }
    page.child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_center()
            .child(icon_colored(AppIcon::Agent, ICON_EMPTY, theme::TEXT_SUBTLE))
            .child(
                div()
                    .font_family(theme::display())
                    .text_size(theme::text_title())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.catalog.agent.empty_title")),
            )
            .child(muted(tr("ui.catalog.agent.empty_body")))
            .child(
                button(
                    "agents-empty-new",
                    tr("ui.catalog.agent.new"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| open_new(this, None, window, cx))),
            ),
    )
}

/// Esc: closes the "new" or "delete" dialog, unless it is working. `false`: none was open.
pub fn close_dialog(shell: &mut Shell) -> bool {
    let st = &mut shell.agents;
    let open = st.delete.is_some() || st.new.is_some();
    if let Some(delete) = &st.delete {
        if !delete.busy {
            st.delete = None;
        }
    } else if st.new.as_ref().is_some_and(|d| !d.busy) {
        st.new = None;
    }
    open
}
