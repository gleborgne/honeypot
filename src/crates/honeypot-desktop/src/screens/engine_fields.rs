//! The model and the effort of an agent, as every form asks for them: a name to type or to
//! choose among the models of the harness, and the effort levels of that model.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;

use super::pickers::{self, Menu, below, menu_box, menu_row, menu_title};
use crate::app::Shell;
use crate::harness_models::{self, Failure};
use crate::screens::catalog_kit::harness_label;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::engine_choice::{self, EffortNote};

/// The form a model field stands in: two fields on screen never open together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPlace {
    Agent,
    NewTask,
    Prepare,
    Launch,
    NewAgent,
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

/// The text field of the model with the button of its list, when the harness has one. `pick` gets the model chosen in
/// the list, empty for the default of the harness.
pub fn model_field(
    place: ModelPlace,
    harness: &str,
    input: &Entity<InputState>,
    open: Option<Menu>,
    pick: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Copy + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    if !harness_models::has_list(harness) {
        return div().child(Input::new(input));
    }
    harness_models::ensure(harness, cx);
    let menu = Menu::Models(place);
    let asked = harness.to_owned();
    let button = square_button(
        SharedString::from(format!("models-{place:?}")),
        AppIcon::ChevronDown,
        vec![tr("ui.catalog.models.choose")],
        SquareKind::Outline,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        harness_models::refresh(&asked, cx);
        pickers::toggle(this, menu, cx);
    }));
    let list = (open == Some(menu)).then(|| {
        let current = input.read(cx).value().trim().to_owned();
        below(model_menu(harness, &current, pick, cx), true)
    });
    div()
        .relative()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(Input::new(input)))
        .child(button)
        .children(list)
}

/// The same choice without the text field: only the models of the list, or the default one.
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

/// The effort chips of `model`, "harness default" first, and a line when something is off.
pub fn effort_field(
    prefix: &'static str,
    harness: &str,
    model: &str,
    current: Option<&str>,
    busy: bool,
    pick: impl Fn(&mut Shell, Option<String>, &mut Window, &mut Context<Shell>) + Copy + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let list = harness_models::list(harness);
    let choices = engine_choice::effort_choices(list.as_deref(), model, current);
    let mut chips = div().flex().flex_wrap().gap_1p5();
    for level in std::iter::once(None).chain(choices.levels.into_iter().map(Some)) {
        let selected = current == level.as_deref();
        let mut chip = choice(
            SharedString::from(format!(
                "{prefix}-{}",
                level.as_deref().unwrap_or("default")
            )),
            effort_label(level.as_deref()),
            selected,
        );
        if !busy && !selected {
            chip = chip.on_click(
                cx.listener(move |shell, _, window, cx| pick(shell, level.clone(), window, cx)),
            );
        }
        chips = chips.child(chip);
    }
    let note = choices.note.map(|note| match note {
        EffortNote::NoSetting => tr("ui.catalog.effort.no_setting"),
        EffortNote::NotOffered => tr("ui.catalog.effort.not_offered"),
    });
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(chips)
        .children(note.map(muted))
}
