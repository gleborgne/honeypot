//! What the forms share about the model and the effort of an agent. The button that chooses them
//! is in `engine_picker.rs`; the first-launch guide keeps a plain list of models.

use gpui_kit::*;

use super::pickers::{self, Menu, below, menu_box, menu_row, menu_title};
use crate::app::Shell;
use crate::harness_models::{self, Failure};
use crate::screens::catalog_kit::harness_label;
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::engine_choice;

/// The form a model field stands in: two fields on screen never open together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPlace {
    Agent,
    NewTask,
    Prepare,
    Launch,
    ConciergeNew,
    Concierge,
    Chat,
    Guide,
    GuideConcierge,
}

/// Does the harness accept `effort` for `model`? Yes while its models are not known.
pub fn offers(harness: &str, model: &str, effort: Option<&str>) -> bool {
    engine_choice::offers(harness_models::list(harness).as_deref(), model, effort)
}

/// The name of an effort level; the word of the harness when we have no name for it.
pub(super) fn effort_label(effort: Option<&str>) -> SharedString {
    match effort {
        None => tr("ui.catalog.effort.default"),
        Some(level) => match engine_choice::effort_key(level) {
            Some(key) => tr(key),
            None => level.to_owned().into(),
        },
    }
}

/// The model alone in a simple field: one of the list, or the default one.
pub fn model_select(
    place: ModelPlace,
    harness: &str,
    current: Option<&str>,
    open: Option<Menu>,
    pick: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Copy + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    harness_models::ensure(harness, cx);
    let menu = Menu::Models(place);
    let open = open == Some(menu);
    let current = current.unwrap_or_default();
    let list = harness_models::list(harness);
    let known = list.as_deref().and_then(|list| list.find(current));
    let name: SharedString = match known {
        _ if current.is_empty() => tr("ui.catalog.models.default"),
        Some(model) => model.name.clone().into(),
        None => current.to_owned().into(),
    };
    let id = match place {
        ModelPlace::GuideConcierge => "models-guide-concierge",
        _ => "models-guide",
    };
    let asked = harness.to_owned();
    let field = pickers::select(id, tr("ui.guide.agents.model"), name, open).on_click(cx.listener(
        move |this, _, _, cx| {
            harness_models::refresh(&asked, cx);
            pickers::toggle(this, menu, cx);
        },
    ));
    let list = open.then(|| below(model_menu(harness, current, pick, cx), false));
    div().relative().child(field).children(list)
}

fn model_menu(
    harness: &str,
    current: &str,
    pick: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Copy + 'static,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let known = harness_models::known(harness);
    let named = |key| trf(key, &[("harness", harness_label(harness).to_string())]);
    let mut view = menu_box("models-menu").child(menu_title(named("ui.catalog.models.title")));
    let list = known.list.as_deref();
    let default = list.and_then(|l| l.default.as_ref());
    let first = (
        String::new(),
        tr("ui.catalog.models.default").to_string(),
        default.map(|m| m.name.clone()).unwrap_or_default(),
        current.is_empty(),
    );
    let chosen = list.and_then(|l| l.find(current)).map(|m| &m.id);
    let models = list.into_iter().flat_map(|l| &l.models).map(|m| {
        let hint = if m.id == m.name { "" } else { &m.id };
        let on = !current.is_empty() && chosen == Some(&m.id);
        (m.id.clone(), m.name.clone(), hint.to_owned(), on)
    });
    for (id, name, hint, on) in std::iter::once(first).chain(models) {
        view = view.child(
            menu_row(format!("model-{id}"), name, hint, on).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.open_menu = None;
                    pick(this, id.clone(), window, cx);
                    cx.notify();
                },
            )),
        );
    }
    let state = match known.failure {
        _ if known.loading && list.is_none() => Some("ui.catalog.models.loading"),
        _ if known.loading => None,
        Some(Failure::NotInstalled) => Some("ui.catalog.models.missing"),
        Some(Failure::NoAnswer) => Some("ui.catalog.models.failed"),
        None => None,
    };
    view.children(state.map(|key| menu_title(named(key))))
}
