//! Step 1 of the guide: who works. The agents of this computer, then the main one and the
//! concierge, each with its model.
//!
//! In a first run the choices are written with the root folder, at the next step. When the
//! service runs already, the page shows what the files say, and only what changed is saved.

use std::time::Duration;

use gpui_kit::*;

use super::steps::frame;
use super::tool_rows::rows;
use super::{Step, back, error_line, footer, go, heading, is_running, note, onward, spacer};
use crate::app::Shell;
use crate::screens::engine_fields::{ModelPlace, model_select};
use crate::screens::global_settings::{run, toggle};
use crate::screens::pickers::{self, GuideMenu, Menu, below, menu_box, menu_row};
use crate::{harness_check, harness_models};
use honeypot_client::concierge::{
    AgentDraft as ConciergeDraft, AgentPatch, ConciergeView, ConciergeWrite,
};
use honeypot_client::config::{AgentDraft, ConfigDiagnostic, WriteOutcome};
use honeypot_client::*;
use honeypot_config::Team;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::guide::{self, Engine, kept_or_first};

/// The agents of a new root folder that the main choice sets.
const MAIN_AGENTS: [&str; 2] = ["dev", "chat"];

#[derive(Default)]
pub(super) struct Choices {
    pub main: Option<Engine>,
    pub concierge: Option<Engine>,
    pub concierge_off: bool,
    /// The person chose what the concierge runs on: it no longer follows the main agent.
    touched: bool,
    pub others_open: bool,
    /// The person saw these choices.
    seen: bool,
    /// What the files of the running root folder say.
    before: Option<Before>,
    loading: bool,
    saving: bool,
    error: Option<SharedString>,
}

struct Before {
    /// Name, hash and content of the files of the main agent.
    mains: Vec<(String, String, AgentDraft)>,
    main: Option<Engine>,
    concierge: Option<Engine>,
    /// `concierge` comes from its file; else HoneyPot chose it.
    concierge_file: bool,
    concierge_off: bool,
}

/// The harnesses that can work now; `None` while the check runs.
fn ready() -> Option<Vec<String>> {
    harness_check::health().map(|health| guide::ready(&health))
}

fn fill(shell: &mut Shell) {
    let Some(ready) = ready() else { return };
    let able = guide::for_concierge(&ready);
    let choices = &mut shell.startup.agents;
    // The files of a running root folder decide, even for an agent that cannot work now.
    if choices.before.is_some() {
        if choices.concierge.is_none() {
            choices.concierge = able.first().map(|h| Engine::concierge(h));
        }
        return;
    }
    choices.main = kept_or_first(choices.main.take(), &ready, Engine::main);
    let follows = choices.main.as_ref().map(|m| Engine::concierge(&m.harness));
    let current = choices.concierge.take().filter(|_| choices.touched);
    choices.concierge = kept_or_first(current.or(follows), &able, Engine::concierge);
}

/// The agents of the new root folder, and whether the concierge works. `None`: the person did not
/// see the choices, or no agent can work.
pub(super) fn team(shell: &mut Shell) -> Option<(Team, bool)> {
    let choices = &shell.startup.agents;
    if !choices.seen || choices.before.is_some() {
        return None;
    }
    let engine = |engine: &Engine| {
        Some(honeypot_config::Engine {
            harness: harness_models::kind(&engine.harness)?,
            model: engine.model.clone(),
        })
    };
    let team = Team {
        main: engine(choices.main.as_ref()?)?,
        concierge: choices.concierge.as_ref().and_then(engine),
    };
    Some((team, !choices.concierge_off))
}

pub(super) fn summary(shell: &Shell) -> Option<SharedString> {
    let choices = &shell.startup.agents;
    if shell.startup.root.keeps_agents() && choices.before.is_none() {
        return None;
    }
    let main = choices.main.as_ref()?;
    let key = if choices.concierge_off || choices.concierge.is_none() {
        "ui.guide.agents.summary_off"
    } else {
        "ui.guide.agents.summary_on"
    };
    let agent = harness_check::label(&main.harness).to_owned();
    Some(trf(key, &[("agent", agent)]))
}

fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let choices = &mut shell.startup.agents;
    if choices.loading || choices.before.is_some() {
        return;
    }
    choices.loading = true;
    run(
        shell,
        window,
        cx,
        |client| {
            let mains = MAIN_AGENTS.iter().filter_map(|name| {
                let file = client.agent_file(name, None).ok()?;
                Some((file.name, file.hash, file.definition))
            });
            let mains: Vec<_> = mains.collect();
            Ok((mains, concierge(client)?))
        },
        |shell, result, _, _| {
            let choices = &mut shell.startup.agents;
            choices.loading = false;
            let (mains, concierge) = match result {
                Ok(found) => found,
                Err(error) => {
                    // Nothing is known of the files: the page keeps its hands off them.
                    choices.error = Some(error.to_string().into());
                    (Vec::new(), None)
                }
            };
            let main = mains.first().map(|(_, _, agent)| engine_of(agent));
            let off = concierge.as_ref().is_some_and(|view| !view.enabled);
            let concierge_file = concierge.as_ref().is_some_and(|view| view.agent_exists);
            let concierge = concierge.and_then(|view| view.agent).map(|agent| Engine {
                harness: agent.harness,
                model: agent.model,
            });
            choices.main = main.clone();
            choices.concierge = concierge.clone();
            choices.concierge_off = off;
            choices.touched = concierge.is_some();
            choices.before = Some(Before {
                mains,
                main,
                concierge,
                concierge_file,
                concierge_off: off,
            });
        },
    );
}

/// The concierge, waited for: the first answer of the cache is "not yet".
fn concierge(client: &dyn ServiceClient) -> ClientResult<Option<ConciergeView>> {
    for _ in 0..50 {
        match client.concierge() {
            Err(ClientError::Loading) => std::thread::sleep(Duration::from_millis(100)),
            answer => return answer,
        }
    }
    client.concierge()
}

fn engine_of(agent: &AgentDraft) -> Engine {
    Engine {
        harness: agent.harness.clone(),
        model: agent.model.clone(),
    }
}

/// Saves what changed in the running root folder, then goes on.
fn go_on(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let choices = &mut shell.startup.agents;
    choices.error = None;
    let Some(before) = &choices.before else {
        return go(shell, Step::Root, cx);
    };
    let main = choices.main.clone().filter(|_| choices.main != before.main);
    // Only the files that ran on the engine that was shown: the others were set apart on purpose.
    let mains: Vec<_> = before
        .mains
        .iter()
        .filter(|(_, _, agent)| Some(engine_of(agent)) == before.main)
        .cloned()
        .collect();
    let concierge = choices.concierge.clone();
    let concierge =
        concierge.filter(|e| !choices.concierge_off && Some(e) != before.concierge.as_ref());
    let had_concierge = before.concierge.clone().filter(|_| before.concierge_file);
    let switched = choices.concierge_off != before.concierge_off;
    let on = !choices.concierge_off;
    if main.is_none() && concierge.is_none() && !switched {
        return go(shell, Step::Root, cx);
    }
    choices.saving = true;
    cx.notify();
    run(
        shell,
        window,
        cx,
        move |client| {
            if let Some(engine) = main {
                for (name, hash, mut agent) in mains {
                    if agent.harness != engine.harness {
                        // The levels of one harness mean nothing to another.
                        agent.effort = None;
                    }
                    agent.harness = engine.harness.clone();
                    agent.model = engine.model.clone();
                    if let Some(why) = refused(client.save_agent(&name, None, &hash, &agent)?) {
                        return Ok(Some(why));
                    }
                }
            }
            if let Some(engine) = concierge {
                let written = match had_concierge {
                    Some(old) => client.update_concierge_agent(AgentPatch {
                        effort: (old.harness != engine.harness).then_some(None),
                        harness: Some(engine.harness),
                        model: Some(engine.model),
                        fallback: None,
                    })?,
                    None => client.create_concierge_agent(ConciergeDraft {
                        harness: engine.harness,
                        model: engine.model,
                        effort: None,
                    })?,
                };
                let why = match written {
                    ConciergeWrite::Saved => None,
                    ConciergeWrite::Conflict => Some(tr("ui.guide.agents.changed").to_string()),
                    ConciergeWrite::Invalid(why) => Some(lines(&why)),
                };
                if why.is_some() {
                    return Ok(why);
                }
            }
            if switched {
                let mut settings = client.concierge_settings()?;
                settings.enabled = on;
                client.save_concierge_settings(settings)?;
            }
            Ok(None)
        },
        |shell, result: ClientResult<Option<String>>, _, cx| {
            let choices = &mut shell.startup.agents;
            choices.saving = false;
            let error = result.unwrap_or_else(|error| Some(error.to_string()));
            // Read again next time: the files moved.
            choices.before = None;
            choices.error = error.map(SharedString::from);
            if choices.error.is_none() {
                // The settings of the machine hold the switch of the concierge.
                shell.global.view = None;
                go(shell, Step::Root, cx);
            }
        },
    );
}

fn refused<T>(outcome: WriteOutcome<T>) -> Option<String> {
    match outcome {
        WriteOutcome::Saved(_) => None,
        WriteOutcome::Conflict { .. } => Some(tr("ui.guide.agents.changed").to_string()),
        WriteOutcome::Invalid(why) => Some(lines(&why)),
    }
}

fn lines(why: &[ConfigDiagnostic]) -> String {
    let why: Vec<String> = why.iter().map(ConfigDiagnostic::text).collect();
    why.join(" ")
}

// ---------------------------------------------------------------- the page

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    if is_running(shell) && shell.startup.agents.error.is_none() {
        load(shell, window, cx);
    }
    fill(shell);
    let ready = ready();
    shell.startup.agents.seen |= ready.is_some();
    let choices = &shell.startup.agents;
    let any = ready.as_ref().is_some_and(|ready| !ready.is_empty());
    let none = ready.as_ref().is_some_and(Vec::is_empty);
    let lead = if none {
        "ui.guide.agents.lead_none"
    } else {
        "ui.guide.agents.lead"
    };
    let mut content = div()
        .child(heading(tr("ui.guide.agents.title"), tr(lead)))
        .child(rows(shell, cx));
    if choices.loading {
        content = content.child(div().child(spinner("guide-agents-loading")));
    } else if any {
        // A folder with other agents than ours: they stay as they are.
        let main = choices
            .main
            .clone()
            .map(|engine| main_card(shell, &engine, cx));
        let concierge = match choices.concierge.clone() {
            Some(engine) => concierge_card(shell, &engine, cx),
            None => no_concierge(),
        };
        content = content.child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .children(main)
                .child(concierge),
        );
    } else if none {
        content = content.child(note(AppIcon::Info, tr("ui.guide.agents.then")));
    }
    content = content.children(choices.error.clone().map(error_line));
    let next = if none {
        onward(tr("ui.guide.agents.without"), BtnKind::Secondary)
    } else {
        onward(tr("ui.guide.next"), BtnKind::Primary)
    };
    let next = if choices.saving || choices.loading || ready.is_none() {
        disabled(next)
    } else {
        next.on_click(cx.listener(|shell, _, window, cx| go_on(shell, window, cx)))
    };
    let foot = footer()
        .child(back(Step::Welcome, cx))
        .child(spacer())
        .child(next);
    frame(shell, content, foot, window, cx)
}

fn role_card(sign: AppIcon, title: SharedString, switch: Option<Stateful<Div>>) -> Div {
    card().flex_1().min_w(px(300.)).p_4().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(24.))
            .child(icon(sign, ICON))
            .child(
                div()
                    .flex_1()
                    .text_size(theme::text_heading())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .children(switch),
    )
}

fn main_card(shell: &Shell, engine: &Engine, cx: &mut Context<Shell>) -> Div {
    let models = model_select(
        ModelPlace::Guide,
        &engine.harness,
        engine.model.as_deref(),
        shell.open_menu,
        |shell, model, _, _| {
            if let Some(main) = &mut shell.startup.agents.main {
                main.model = (!model.is_empty()).then_some(model);
            }
        },
        cx,
    );
    role_card(AppIcon::FormatCode, tr("ui.guide.agents.main"), None)
        .child(muted(tr("ui.guide.agents.main_help")))
        .child(engine_row(tool_select(shell, engine, true, cx), models))
}

/// None of the agents that are ready can be the concierge.
fn no_concierge() -> Div {
    role_card(AppIcon::Concierge, tr("ui.guide.agents.concierge"), None)
        .child(muted(tr("ui.guide.agents.concierge_help")))
        .child(muted(tr("ui.guide.agents.concierge_none")))
}

fn concierge_card(shell: &Shell, engine: &Engine, cx: &mut Context<Shell>) -> Div {
    let on = !shell.startup.agents.concierge_off;
    let switch = toggle("guide-concierge", on, true)
        .role(Role::Switch)
        .aria_label(tr("ui.guide.agents.concierge"))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .on_click(cx.listener(|shell, _, _, cx| {
            let choices = &mut shell.startup.agents;
            choices.concierge_off = !choices.concierge_off;
            cx.notify();
        }));
    let card = role_card(
        AppIcon::Concierge,
        tr("ui.guide.agents.concierge"),
        Some(switch),
    );
    if !on {
        return card.child(muted(tr("ui.guide.agents.concierge_off")));
    }
    let models = model_select(
        ModelPlace::GuideConcierge,
        &engine.harness,
        engine.model.as_deref(),
        shell.open_menu,
        |shell, model, _, _| {
            let choices = &mut shell.startup.agents;
            choices.touched = true;
            if let Some(concierge) = &mut choices.concierge {
                concierge.model = (!model.is_empty()).then_some(model);
            }
        },
        cx,
    );
    card.child(muted(tr("ui.guide.agents.concierge_help")))
        .child(engine_row(tool_select(shell, engine, false, cx), models))
        .child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.guide.agents.concierge_cost")),
        )
}

fn engine_row(tool: Div, model: Div) -> Div {
    let field = |label: &str, select: Div| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(section_label(tr(label)))
            .child(select)
    };
    div()
        .flex()
        .gap_3()
        .child(field("ui.guide.agents.tool", tool))
        .child(field("ui.guide.agents.model", model))
}

fn tool_select(shell: &Shell, engine: &Engine, main: bool, cx: &mut Context<Shell>) -> Div {
    let (id, menu) = if main {
        ("guide-tool", Menu::Guide(GuideMenu::Main))
    } else {
        ("guide-tool-concierge", Menu::Guide(GuideMenu::Concierge))
    };
    let open = shell.open_menu == Some(menu);
    let name = harness_check::label(&engine.harness).to_owned();
    let field = pickers::select(id, tr("ui.guide.agents.tool"), name, open)
        .on_click(cx.listener(move |shell, _, _, cx| pickers::toggle(shell, menu, cx)));
    let list = open.then(|| {
        let mut list = menu_box("guide-tools");
        let ready = ready().unwrap_or_default();
        let offered = if main {
            ready
        } else {
            guide::for_concierge(&ready)
        };
        for harness in offered {
            let row = menu_row(
                format!("guide-tool-{harness}"),
                harness_check::label(&harness).to_owned(),
                String::new(),
                harness == engine.harness,
            );
            list = list.child(row.on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                pick_tool(shell, &harness, main);
                cx.notify();
            })));
        }
        below(list, false)
    });
    div().relative().child(field).children(list)
}

fn pick_tool(shell: &mut Shell, harness: &str, main: bool) {
    let choices = &mut shell.startup.agents;
    let current = if main {
        &mut choices.main
    } else {
        choices.touched = true;
        &mut choices.concierge
    };
    // The same tool again: its model stays.
    if current.as_ref().is_some_and(|e| e.harness == harness) {
        return;
    }
    *current = Some(if main {
        Engine::main(harness)
    } else {
        Engine::concierge(harness)
    });
}

/// Can an agent work now? Only a known "no" counts.
pub(super) fn can_work() -> bool {
    ready().is_none_or(|ready| !ready.is_empty())
}

/// A calm line saying which harnesses of `used` are not installed, or `None`. For the screens
/// that show agents (header, agent page): call it with the harnesses they use.
pub fn harness_notice(used: &[&str]) -> Option<Div> {
    let text = harness_check::missing_notice(used)?;
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme::radius_small())
            .bg(c(theme::SURFACE_MUTED))
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(div().pt(px(2.)).child(icon(AppIcon::Info, ICON_SMALL)))
            .child(div().flex_1().min_w_0().child(text)),
    )
}
