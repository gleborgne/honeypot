//! Orchestrations: the files seen from the project filter, and an editor for one of them. The
//! editor shows one file in two views over one draft: a step editor next to the flow summary,
//! and the raw YAML checked by the service as you type. One Save, one unsaved-changes guard,
//! one conflict flow. Saving from the step editor writes the changes onto the text, so the
//! comments and the keys the editor does not show stay.

use gpui_kit::*;
use honeypot_core::ProjectId;

use super::catalog_kit::*;
use crate::app::Shell;
use honeypot_client::Scope;
use honeypot_client::config::OrchestrationFile;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self};
use honeypot_view::catalog_draft as draft;
use honeypot_view::viewmodel::TagKind;

mod detail;
mod form;
mod new_delete;
mod opening;
mod saving;
mod step_cards;
mod step_fields;
mod views;

use detail::detail;
use form::OrchForm;
use new_delete::{delete_dialog, new_dialog, open_new};
pub use opening::load;
use opening::request;

#[derive(Default)]
pub struct OrchState {
    list: Vec<OrchestrationSummary>,
    /// Names of the agents seen from the filter: the step editor's pickers.
    agents: Vec<String>,
    seen_from: Option<Option<ProjectId>>,
    doc: Option<OrchDoc>,
    opening: bool,
    pending: Option<Pending>,
    new: Option<NewDialog>,
    delete: Option<DeleteDialog>,
    demo: Option<String>,
    demo_taken: bool,
}

struct OrchDoc {
    doc: Doc,
    /// `None` while the text does not read as an orchestration: only the YAML view works.
    form: Option<OrchForm>,
}

impl OrchDoc {
    fn dirty(&self, cx: &App) -> bool {
        let text_changed = self.doc.text(cx) != self.doc.base_text;
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => text_changed || form.def(cx) != form.base,
            _ => text_changed,
        }
    }

    /// The text a save writes: in the step editor, its changes written onto the text.
    fn save_text(&self, cx: &App) -> String {
        let text = self.doc.text(cx);
        match (&self.doc.view, &self.form) {
            (ViewMode::Form, Some(form)) => {
                let def = form.def(cx);
                if def == form.base {
                    text
                } else {
                    draft::render(&text, &def)
                }
            }
            _ => text,
        }
    }
}

fn source_of(item: OrchestrationFile) -> DocSource {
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
    let dirty = shell
        .orchestrations
        .doc
        .as_ref()
        .is_some_and(|d| d.dirty(cx));
    let open_name = shell
        .orchestrations
        .doc
        .as_ref()
        .map(|d| d.doc.name.clone());
    let mut rows = Vec::new();
    for (ix, orch) in shell.orchestrations.list.iter().enumerate() {
        let selected = open_name.as_deref() == Some(orch.id.as_str());
        let subtitle = if orch.description.is_empty() {
            trn("ui.catalog.orch.steps_count", orch.steps.len()).to_string()
        } else {
            orch.description.clone()
        };
        let mut tags = Vec::new();
        if orch.scope == Scope::Project {
            tags.push(tag(tr("ui.scope.project"), TagKind::Info));
        }
        if !orch.valid {
            tags.push(tag(tr("ui.orch.invalid"), TagKind::Bad));
        }
        let name = orch.id.clone();
        rows.push(
            list_row(
                SharedString::from(format!("orch-{ix}")),
                orch.id.clone(),
                subtitle,
                tags,
                selected,
                selected && dirty,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.orchestrations.doc.as_ref().map(|d| &d.doc.name) != Some(&name) {
                    request(this, Pending::Open(name.clone()), window, cx);
                }
            }))
            .into_any_element(),
        );
    }
    let empty = shell.orchestrations.list.is_empty().then(|| {
        div()
            .px_2()
            .py_3()
            .child(muted(tr("ui.orch.empty")))
            .into_any_element()
    });
    let list = list_column(
        "orch-list",
        trn("ui.orch.count", shell.orchestrations.list.len()),
        tr("ui.catalog.orch.new"),
        |this, window, cx| request(this, Pending::New, window, cx),
        rows,
        empty,
        cx,
    );
    let body = if shell.orchestrations.doc.is_some() {
        detail(shell, dirty, cx)
    } else {
        page_scroller("orch-page", empty_page(shell, cx))
    };
    // The first file comes by itself once it is read: only the next ones are chosen.
    let id = ("orch-open", usize::from(open_name.is_some()));
    let body = (shell.veils).turning(id, open_name, theme::BG, body);
    let page = div().relative().size_full().flex().child(list).child(body);
    page.into_any_element()
}

/// The "new" and "delete" dialogs, drawn over the whole window.
pub fn dialogs(shell: &mut Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.orchestrations.delete.is_some() {
        return Some(delete_dialog(shell, cx));
    }
    let open = shell.orchestrations.new.is_some();
    open.then(|| new_dialog(shell, cx))
}

fn empty_page(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let page = div().w_full().max_w(px(640.)).p_6().pt(px(80.));
    if shell.orchestrations.opening || !shell.orchestrations.list.is_empty() {
        return page.child(muted(tr("ui.catalog.loading")));
    }
    page.child(
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_center()
            .child(icon_colored(
                AppIcon::Workflow,
                ICON_EMPTY,
                theme::TEXT_SUBTLE,
            ))
            .child(
                div()
                    .font_family(theme::display())
                    .text_size(theme::text_title())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.catalog.orch.empty_title")),
            )
            .child(muted(tr("ui.catalog.orch.empty_body")))
            .child(
                button(
                    "orch-empty-new",
                    tr("ui.catalog.orch.new"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(|this, _, window, cx| open_new(this, None, window, cx))),
            ),
    )
}

/// Esc: closes the "new" or "delete" dialog, unless it is working. `false`: none was open.
pub fn close_dialog(shell: &mut Shell) -> bool {
    let st = &mut shell.orchestrations;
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
