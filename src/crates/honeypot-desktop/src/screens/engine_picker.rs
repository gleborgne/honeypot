//! What an agent runs on, in one button: its harness, its model and its effort. The same everywhere
//! a model is chosen: a search, the harnesses at the left, their models, the effort at the bottom.

use gpui_kit::component::input::{Enter, Input};
use gpui_kit::*;

use super::catalog_kit::harness_label;
use super::engine_fields::effort_label;
use super::link_picker;
use super::pickers::{Menu, below};
use super::thread::agent_controls::{above, menu_button_with};
use crate::app::Shell;
use crate::harness_models::{self, Failure};
use honeypot_ui::components::*;
use honeypot_ui::harness_logo::harness_logo;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::engine_choice::{self as model, Current, EffortNote, ModelLine};

const WIDTH: f32 = 440.;
const RAIL: f32 = 52.;
/// Six models, so that the box does not move from one harness to the next.
const LIST: f32 = 252.;
/// A level of the effort.
const STOP: f32 = 30.;

/// What the human picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    /// Empty `model`: the default of the harness.
    Model { harness: String, model: String },
    /// `None`: the default of the model.
    Effort(Option<String>),
    /// No model of its own: the one of the agent. Only for a role ([`OfRole`]).
    AsAgent,
}

/// The picker chooses for a role of the team, which may keep the model of the agent.
pub struct OfRole {
    /// What a screen reader says of the button.
    pub label: SharedString,
    /// Nothing else is chosen: `harness` is only the one shown first.
    pub as_agent: bool,
}

/// How the button stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// A field of a form, as wide as its place.
    Field,
    /// Flat, in a message box at the bottom of the window.
    Flat,
}

/// What another harness than the one in use opens: a session cannot change its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    /// One more agent in the task.
    Agent,
    /// Another chat.
    Chat,
}

impl Opens {
    fn hint(self) -> SharedString {
        tr(match self {
            Self::Agent => "ui.thread.new_agent.tab",
            Self::Chat => "ui.chats.new",
        })
    }

    fn note(self) -> SharedString {
        tr(match self {
            Self::Agent => "ui.engine.new_agent",
            Self::Chat => "ui.engine.new_chat",
        })
    }
}

/// What the picker shows and offers.
pub struct Engine {
    pub id: &'static str,
    pub menu: Menu,
    pub look: Look,
    /// Those one can go to, the one in use included.
    pub harnesses: Vec<String>,
    pub harness: String,
    /// Empty: the default of the harness.
    pub model: String,
    pub effort: Option<String>,
    pub models: bool,
    pub efforts: bool,
    /// "Harness default" is a choice. A conversation that runs has a model already.
    pub defaults: bool,
    /// `None`: another harness takes the place of this one, with nothing to say about it.
    pub opens: Option<Opens>,
    pub of_role: Option<OfRole>,
    pub busy: bool,
}

impl Engine {
    fn as_agent(&self) -> bool {
        self.of_role.as_ref().is_some_and(|role| role.as_agent)
    }
}

/// The logo of a harness, by the name the agent files give it.
fn logo(harness: &str, size: f32) -> AnyElement {
    match harness_models::kind(harness) {
        Some(kind) => harness_logo(kind, size),
        None => icon(AppIcon::Agent, size).into_any_element(),
    }
}

fn open(shell: &mut Shell, menu: Menu, many: bool, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.open_menu == Some(menu) {
        shell.open_menu = None;
        return cx.notify();
    }
    shell.open_menu = Some(menu);
    shell.engine_shown = None;
    link_picker::start_search(shell, window, cx);
    shell.picker_search.update(cx, |input, cx| {
        input.set_placeholder(search_words(many), window, cx);
    });
    cx.notify();
}

fn search_words(many: bool) -> SharedString {
    tr(if many {
        "ui.engine.search_all"
    } else {
        "ui.engine.search"
    })
}

/// The button, and its box when it is open. `pick` gets each choice at once.
pub fn picker(
    shell: &Shell,
    engine: Engine,
    pick: impl Fn(&mut Shell, Pick, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    harness_models::ensure(&engine.harness, cx);
    let (menu, many, busy) = (engine.menu, engine.harnesses.len() > 1, engine.busy);
    let is_open = shell.open_menu == Some(menu);
    let asked = engine.harness.clone();
    let press = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        if busy {
            return;
        }
        harness_models::refresh(&asked, cx);
        open(shell, menu, many, window, cx);
    };
    let button = match engine.look {
        Look::Flat => {
            let tip = tr("ui.talk.model");
            let label = face(&engine).into_any_element();
            menu_button_with(engine.id, tip, label, press, cx)
        }
        Look::Field => field(&engine, is_open).on_click(
            cx.listener(move |shell, _: &ClickEvent, window, cx| press(shell, window, cx)),
        ),
    };
    let button = if engine.busy {
        disabled(button)
    } else {
        button
    };
    let panel = is_open.then(|| {
        let panel = panel(shell, &engine, pick, cx);
        match engine.look {
            Look::Flat => above(panel, true),
            Look::Field => below(panel, false),
        }
    });
    div().relative().min_w_0().child(button).children(panel)
}

/// "Opus 5.5 · High", after the logo.
fn face(engine: &Engine) -> Div {
    let name_of = |name: SharedString| {
        div()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
    };
    let face = div().flex().min_w_0().items_center().gap_2();
    if engine.as_agent() {
        return face
            .child(icon_colored(AppIcon::Agent, ICON, theme::TEXT_SUBTLE))
            .child(name_of(tr("ui.roles.as_agent")));
    }
    let list = harness_models::list(&engine.harness);
    let name: SharedString = match engine.model.trim() {
        "" if engine.defaults => tr("ui.catalog.models.default"),
        "" => tr("ui.talk.model.default"),
        name => model::model_title(list.as_deref(), name).into(),
    };
    let effort = engine.effort.as_deref().map(|effort| {
        div()
            .flex_none()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(effort_label(Some(effort)))
    });
    face.child(logo(&engine.harness, ICON))
        .child(name_of(name))
        .children(effort)
}

fn field(engine: &Engine, is_open: bool) -> Stateful<Div> {
    let words = [
        tr("ui.talk.model").to_string(),
        harness_label(&engine.harness).to_string(),
        engine.model.clone(),
    ];
    let label = match &engine.of_role {
        Some(role) => role.label.clone(),
        None => words.join(" ").trim().to_owned().into(),
    };
    focusable(
        div()
            .id(engine.id)
            .flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .h(px(TALL))
            .px_3()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(is_open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .child(face(engine))
            .child(icon_colored(
                AppIcon::ChevronDown,
                ICON_SMALL,
                theme::TEXT_SUBTLE,
            )),
    )
}

fn panel(
    shell: &Shell,
    engine: &Engine,
    pick: impl Fn(&mut Shell, Pick, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let many = engine.harnesses.len() > 1;
    let view = div()
        .id("engine-picker")
        .occlude()
        .w(px(WIDTH))
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating());
    let effort = |cx: &mut Context<Shell>| {
        let offered = engine.efforts && !engine.as_agent();
        offered.then(|| effort_bar(engine, pick.clone(), cx))
    };
    if !engine.models {
        return view.children(effort(cx));
    }
    let shown = shell.engine_shown.clone();
    let shown = shown.filter(|name| engine.harnesses.contains(name));
    let shown = shown.unwrap_or_else(|| engine.harness.clone());
    let query = shell.picker_search.read(cx).value();
    let searches = !query.trim().is_empty();
    for harness in &engine.harnesses {
        // A search looks in them all.
        if searches || *harness == shown {
            harness_models::ensure(harness, cx);
        }
    }
    let known: Vec<_> = engine
        .harnesses
        .iter()
        .map(|h| (h, harness_models::known(h)))
        .collect();
    let lists: Vec<_> = known
        .iter()
        .map(|(h, k)| (h.as_str(), k.list.as_deref()))
        .collect();
    let current = match engine.as_agent() {
        // None of the lines is the one in use.
        true => Current {
            harness: "",
            model: "",
        },
        false => Current {
            harness: &engine.harness,
            model: engine.model.trim(),
        },
    };
    let lines = model::model_lines(&lists, &shown, current, &query);
    let typed = model::typed_model(&lines, &query);

    let mut rows: Vec<Stateful<Div>> = Vec::new();
    // What Enter takes: the first line.
    let mut first: Option<Pick> = None;
    let mut add = |line: ModelLine, name: SharedString, hint: Option<String>, logo: bool| {
        let choice = Pick::Model {
            harness: line.harness.clone(),
            model: line.id.clone(),
        };
        first.get_or_insert_with(|| choice.clone());
        let pick = pick.clone();
        rows.push(row(&line, name, hint, logo).on_click(cx.listener(
            move |shell, _, window, cx| {
                take(shell, &pick, choice.clone(), window, cx);
            },
        )));
    };
    // First, and above the models of any harness.
    let as_agent = engine.of_role.as_ref().filter(|_| !searches).map(|role| {
        let line = ModelLine {
            harness: "as".to_owned(),
            id: "agent".to_owned(),
            name: String::new(),
            on: role.as_agent,
        };
        let pick = pick.clone();
        let row = row(&line, tr("ui.roles.as_agent"), None, false);
        let row = row.on_click(cx.listener(move |shell, _, window, cx| {
            take(shell, &pick, Pick::AsAgent, window, cx);
        }));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .p_1()
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(row)
    });
    let other_session = !engine.defaults && shown != engine.harness;
    if (engine.defaults || other_session) && !searches {
        let list = lists
            .iter()
            .find(|(h, _)| *h == shown)
            .and_then(|(_, list)| *list);
        let default = list.and_then(|list| list.default.as_ref());
        let line = ModelLine {
            on: shown == current.harness && current.model.is_empty(),
            harness: shown.clone(),
            id: String::new(),
            name: String::new(),
        };
        let hint = default.map(|model| model.name.clone());
        add(line, tr("ui.catalog.models.default"), hint, false);
    }
    for line in lines {
        let name = line.name.clone().into();
        let hint = (engine.opens)
            .filter(|_| line.harness != engine.harness)
            .map(|opens| opens.hint().to_string());
        add(line, name, hint, searches && many);
    }
    if let Some(typed) = typed {
        let line = ModelLine {
            harness: shown.clone(),
            id: typed.clone(),
            name: typed.clone(),
            on: false,
        };
        let name = trf("ui.engine.use", &[("model", typed)]);
        add(line, name, None, many);
    }
    let state = known
        .iter()
        .find(|(h, _)| **h == shown)
        .map(|(_, known)| known);
    let named = |key| trf(key, &[("harness", harness_label(&shown).to_string())]);
    let note = state.and_then(|known| match known.failure {
        _ if !harness_models::has_list(&shown) => Some(tr("ui.engine.typed")),
        _ if known.loading && known.list.is_none() => Some(named("ui.catalog.models.loading")),
        _ if known.loading => None,
        Some(Failure::NotInstalled) => Some(named("ui.catalog.models.missing")),
        Some(Failure::NoAnswer) => Some(named("ui.catalog.models.failed")),
        None if rows.is_empty() => Some(tr("ui.engine.none")),
        None => None,
    });
    let enter = pick.clone();
    let search = div()
        .px_1p5()
        .py_1()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .capture_action(cx.listener(move |shell, _: &Enter, window, cx| {
            cx.stop_propagation();
            if let Some(first) = first.clone().filter(|_| searches) {
                take(shell, &enter, first, window, cx);
            }
        }))
        .child(
            Input::new(&shell.picker_search)
                .appearance(false)
                .prefix(icon_colored(
                    AppIcon::Search,
                    ICON_SMALL,
                    theme::TEXT_SUBTLE,
                ))
                .aria_label(search_words(many)),
        );
    let rail = many.then(|| rail(engine, &shown, cx));
    let list = div()
        .id("engine-models")
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_1()
        .overflow_y_scroll()
        .children(rows)
        .children(note.map(|note| muted(note).px_2().py_2()));
    view.child(search)
        .children(as_agent)
        .child(div().flex().h(px(LIST)).children(rail).child(list))
        .children(if other_session {
            (engine.opens).map(|opens| muted(opens.note()).px_3().py_2())
        } else {
            effort(cx)
        })
}

/// A model is the last thing one picks: the box closes.
fn take(
    shell: &mut Shell,
    pick: &impl Fn(&mut Shell, Pick, &mut Window, &mut Context<Shell>),
    choice: Pick,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.open_menu = None;
    pick(shell, choice, window, cx);
    cx.notify();
}

/// The harnesses: a click shows the models of one, and changes nothing yet.
fn rail(engine: &Engine, shown: &str, cx: &mut Context<Shell>) -> Div {
    let buttons = engine.harnesses.iter().map(|harness| {
        let on = harness == shown;
        let (name, asked) = (harness_label(harness), harness.clone());
        let button = div()
            .id(SharedString::from(format!("engine-harness-{harness}")))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Tab)
            .aria_label(name.clone())
            .aria_selected(on)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |shell, _, _, cx| {
                harness_models::refresh(&asked, cx);
                shell.engine_shown = Some(asked.clone());
                cx.notify();
            }))
            .child(logo(harness, 20.));
        let button = if on {
            button.bg(c(theme::SURFACE_MUTED))
        } else {
            button
        };
        with_tooltip(focusable(button), name)
    });
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_center()
        .gap_1()
        .w(px(RAIL))
        .h_full()
        .py_1p5()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .children(buttons.collect::<Vec<_>>())
}

fn row(line: &ModelLine, name: SharedString, hint: Option<String>, sign: bool) -> Stateful<Div> {
    let id = format!("engine-{}-{}", line.harness, line.id);
    let view = div()
        .id(SharedString::from(id))
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .min_h(px(38.))
        .px_2()
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(name.clone())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .children(sign.then(|| logo(&line.harness, ICON)))
        .child(div().flex_1().min_w_0().truncate().child(name))
        .children(hint.map(|hint| {
            div()
                .flex_none()
                .max_w(px(150.))
                .truncate()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(hint)
        }))
        .children(line.on.then(|| icon(AppIcon::Check, ICON)));
    let view = focusable(view);
    if line.on {
        view.bg(c(theme::SURFACE_MUTED))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        view
    }
}

/// The levels of the model in use on one line, the lowest at the left: a click sets one, and the
/// box stays open.
fn effort_bar(
    engine: &Engine,
    pick: impl Fn(&mut Shell, Pick, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let list = harness_models::list(&engine.harness);
    let current = engine.effort.as_deref();
    let choices = model::effort_choices(list.as_deref(), engine.model.trim(), current);
    let at = choices
        .levels
        .iter()
        .position(|level| current == Some(level.as_str()));
    let count = choices.levels.len();
    let stops = choices.levels.iter().enumerate().map(|(n, level)| {
        let (set, pick) = (Some(level.clone()), pick.clone());
        let name = effort_label(Some(level));
        let filled = at.is_some_and(|at| n <= at);
        let mark = if at == Some(n) {
            div()
                .size(px(20.))
                .rounded_full()
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER_STRONG))
        } else {
            let dot = if filled {
                theme::SURFACE
            } else {
                theme::TEXT_SUBTLE
            };
            div().size(px(5.)).rounded_full().bg(c(dot))
        };
        let stop = div()
            .id(SharedString::from(format!("engine-effort-{level}")))
            .flex()
            .items_center()
            .justify_center()
            .w(px(STOP))
            .h(px(24.))
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(at == Some(n))
            .on_click(cx.listener(move |shell, _, window, cx| {
                pick(shell, Pick::Effort(set.clone()), window, cx);
                cx.notify();
            }))
            .child(mark);
        let stop = if filled {
            stop.bg(c(theme::TEXT))
        } else {
            stop
        };
        // The two ends follow the shape of the line.
        let stop = if n == 0 { stop.rounded_l_full() } else { stop };
        let stop = if at == Some(n) || n + 1 == count {
            stop.rounded_r_full()
        } else {
            stop
        };
        with_tooltip(focusable(stop), name)
    });
    let line = (count > 0).then(|| {
        div()
            .flex()
            .flex_none()
            .rounded_full()
            .bg(c(theme::SURFACE_MUTED))
            .children(stops.collect::<Vec<_>>())
    });
    let default = (engine.defaults && count > 0).then(|| {
        let chip = choice(
            "engine-effort-default",
            effort_label(None),
            current.is_none(),
        );
        chip.on_click(cx.listener(move |shell, _, window, cx| {
            pick(shell, Pick::Effort(None), window, cx);
            cx.notify();
        }))
    });
    let note = choices.note.map(|note| {
        muted(tr(match note {
            EffortNote::NoSetting => "ui.catalog.effort.no_setting",
            EffortNote::NotOffered => "ui.catalog.effort.not_offered",
        }))
    });
    let label = match current {
        Some(level) => effort_label(Some(level)),
        None => tr("ui.engine.effort"),
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_1()
        .px_3()
        .py_2()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .text_size(theme::text_secondary())
        .children(line.map(|line| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(70.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
                .child(line)
                .children(default)
        }))
        .children(note)
}
