//! The concierge (spec §17): the "Point du concierge" panel at the top of the Board, and its
//! page in the Configuration section (agent file, on/off, schedule, budget, state).
//!
//! The logic (when the panel shows, what the refresh button can do) is in `honeypot_view::concierge`.
//! Settings are saved at once, like the machine page; the agent file is written by the service
//! (`POST` / `PUT /concierge/agent`), never by the app.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::text::TextView;
use gpui_kit::*;
use honeypot_core::TaskId;
use jiff::Timestamp;

use crate::app::Shell;
use crate::harness_check;
use crate::screens::global_settings::{
    harness_label, mono, page_card, run, stepper, stepper_row, switch_row, toggle,
};
use honeypot_client::ClientResult;
use honeypot_client::concierge::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{shared, tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::concierge as vm;
use honeypot_view::viewmodel;

/// One press on the budget of the concierges of the tasks.
const TASK_WAKEUPS_STEP: u32 = 50;
/// The efforts the agent file accepts; `None` is the harness default.
const EFFORTS: [Option<&str>; 5] = [None, Some("low"), Some("medium"), Some("high"), Some("max")];

fn effort_key(effort: Option<&str>) -> &'static str {
    match effort {
        Some("low") => "ui.catalog.effort.low",
        Some("medium") => "ui.catalog.effort.medium",
        Some("high") => "ui.catalog.effort.high",
        Some("max") => "ui.catalog.effort.max",
        _ => "ui.catalog.effort.default",
    }
}

pub struct ConciergeState {
    settings: Option<ConciergeSettings>,
    loading: bool,
    saving: bool,
    /// The agent file is being created.
    creating: bool,
    /// Result of the last save: `Ok` shows "Saved", `Err` the reason.
    status: Option<Result<(), String>>,
    /// The agent file changed on disk since the page read it.
    conflict: bool,
    /// The inputs hold what the service sent (once per load, so typing is never overwritten).
    synced: bool,
    model: Entity<InputState>,
    time: Entity<InputState>,
    time_error: bool,
    /// The agent to create: harness, model and effort.
    draft_harness: Option<String>,
    draft_effort: Option<String>,
    draft_model: Entity<InputState>,
}

impl ConciergeState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            settings: None,
            loading: false,
            saving: false,
            creating: false,
            status: None,
            conflict: false,
            synced: false,
            model: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("ui.concierge.settings.model_placeholder"))
            }),
            time: cx.new(|cx| InputState::new(window, cx).placeholder("09:00")),
            time_error: false,
            draft_harness: None,
            draft_effort: None,
            draft_model: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("ui.concierge.settings.model_placeholder"))
            }),
        }
    }

    /// Fills the inputs from the service's answer.
    fn sync(&mut self, view: &ConciergeView, window: &mut Window, cx: &mut Context<Shell>) {
        let model = view
            .agent
            .as_ref()
            .and_then(|a| a.model.clone())
            .unwrap_or_default();
        self.model
            .update(cx, |input, cx| input.set_value(model, window, cx));
        if let Some(settings) = &self.settings {
            let time = settings.digest_time.clone();
            self.time
                .update(cx, |input, cx| input.set_value(time, window, cx));
        }
        self.synced = true;
    }
}

// ------------------------------------------------------------------ reading and writing

/// Reads the concierge and its settings. Called when the page opens (and by "Reload").
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.concierge_page.loading {
        return;
    }
    let st = &mut shell.concierge_page;
    st.loading = true;
    st.synced = false;
    st.conflict = false;
    run(
        shell,
        window,
        cx,
        |client| {
            let view = client.concierge()?;
            let settings = client.concierge_settings().ok();
            Ok((view, settings))
        },
        |shell, result, window, cx| {
            shell.concierge_page.loading = false;
            match result {
                Ok((view, settings)) => {
                    shell.concierge_page.settings = settings;
                    shell.store.concierge = view.clone();
                    if shell.concierge_page.draft_harness.is_none() {
                        let first = harness_names(shell)
                            .into_iter()
                            .find(|h| !harness_check::is_missing(h));
                        shell.concierge_page.draft_harness = first;
                    }
                    if let Some(view) = view {
                        shell.concierge_page.sync(&view, window, cx);
                    }
                }
                Err(e) => shell.concierge_page.status = Some(Err(e.to_string())),
            }
        },
    );
}

/// The service said the concierge changed: read it again, quietly (what is typed stays).
pub fn reload_quietly(shell: &mut Shell) {
    if let Some(view) = shell
        .store
        .keep(shell.store.client.concierge())
        .filter(|v| v.is_some())
    {
        shell.store.concierge = view;
    }
}

/// "Faire le point": the digest arrives with a service event; until then the panel spins.
pub fn request_digest(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    // Show the spinner at once: the service says "running" with its next event.
    if let Some(view) = shell.store.concierge.as_mut() {
        view.status = ConciergeStatus::Running;
    }
    cx.notify();
    run(
        shell,
        window,
        cx,
        |client| {
            client.request_digest()?;
            client.concierge()
        },
        |shell, result, _, _| match result {
            Ok(view) => shell.store.concierge = view,
            Err(e) => {
                shell.store.error = Some(format!("{} {e}", tr("ui.concierge.refresh_failed")));
                reload_quietly(shell);
            }
        },
    );
}

/// Applies the outcome of a write of the agent file or of the settings.
fn finish(
    shell: &mut Shell,
    result: ClientResult<(ConciergeWrite, Option<ConciergeView>)>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.concierge_page.saving = false;
    shell.concierge_page.creating = false;
    let status = match result {
        Ok((ConciergeWrite::Saved, view)) => {
            shell.concierge_page.conflict = false;
            shell.store.concierge = view.clone();
            if let Some(view) = view {
                shell.concierge_page.sync(&view, window, cx);
            }
            Ok(())
        }
        Ok((ConciergeWrite::Conflict, _)) => {
            shell.concierge_page.conflict = true;
            Err(tr("ui.concierge.settings.conflict").to_string())
        }
        Ok((ConciergeWrite::Invalid(diagnostics), _)) => Err(diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join(" ")),
        Err(e) => Err(e.to_string()),
    };
    shell.concierge_page.status = Some(status);
}

fn save_agent(shell: &mut Shell, patch: AgentPatch, window: &mut Window, cx: &mut Context<Shell>) {
    shell.concierge_page.saving = true;
    shell.concierge_page.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let write = client.update_concierge_agent(patch)?;
            Ok((write, client.concierge()?))
        },
        finish,
    );
}

fn save_settings(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    change: impl FnOnce(&mut ConciergeSettings),
) {
    let Some(mut settings) = shell.concierge_page.settings.clone() else {
        return;
    };
    change(&mut settings);
    shell.concierge_page.saving = true;
    shell.concierge_page.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let saved = client.save_concierge_settings(settings)?;
            Ok((saved, client.concierge()?))
        },
        |shell, result, window, cx| {
            let st = &mut shell.concierge_page;
            st.saving = false;
            st.status = Some(match result {
                Ok((saved, view)) => {
                    st.settings = Some(saved);
                    shell.store.concierge = view;
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            });
            let _ = (window, cx);
        },
    );
}

fn create_agent(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let st = &mut shell.concierge_page;
    let Some(harness) = st.draft_harness.clone() else {
        return;
    };
    let draft = AgentDraft {
        harness,
        model: Some(st.draft_model.read(cx).value().to_string()),
        effort: st.draft_effort.clone(),
    };
    st.creating = true;
    st.status = None;
    run(
        shell,
        window,
        cx,
        move |client| {
            let write = client.create_concierge_agent(draft)?;
            let view = client.concierge()?;
            let settings = client.concierge_settings().ok();
            Ok((write, view, settings))
        },
        |shell, result, window, cx| {
            let result = result.map(|(write, view, settings)| {
                if write == ConciergeWrite::Saved {
                    shell.concierge_page.settings = settings;
                }
                (write, view)
            });
            finish(shell, result, window, cx);
        },
    );
}

fn open_agent_file(shell: &mut Shell) {
    let Some(path) = shell
        .store
        .concierge
        .as_ref()
        .and_then(|v| v.agent_path.clone())
    else {
        return;
    };
    if let Err(e) = crate::opener::open_in_ide(&path.display().to_string()) {
        shell.concierge_page.status = Some(Err(e));
    }
}

// ------------------------------------------------------------------ the Board panel

/// The task a digest link opens: only tasks the Board knows (a closed task is not a link). The
/// project of the link is not compared: the links of a task change after the digest is written.
fn open_digest_link(
    weak: WeakEntity<Shell>,
    known: Vec<TaskId>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    move |url, _, window, cx| {
        if let Some(task) = vm::parse_task_link(url).map(TaskId::from) {
            if known.contains(&task) {
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |shell, cx| shell.open_task(&task, window, cx));
                });
            }
        } else if url.starts_with("https://") || url.starts_with("http://") {
            cx.open_url(url);
        }
    }
}

/// The panel above the Board's calculated summary: the digest, or why there is none. `None`
/// when the concierge shows nothing (off, no agent, not on this service).
pub fn home_panel(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let view = shell.store.concierge.as_ref()?;
    let panel = vm::panel(view)?;
    let now = Timestamp::now();
    let tz = jiff::tz::TimeZone::system();

    let mut head = div().flex().items_center().gap_2().child(icon_colored(
        AppIcon::Concierge,
        ICON,
        theme::TEXT_SUBTLE,
    ));
    head = head.child(
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr("ui.concierge.title")),
    );
    let folded = panel
        .digest
        .is_some_and(|d| crate::prefs::digest_is_folded(&d.published_at.to_string()));
    if let Some(digest) = panel.digest {
        head = head.child(with_tooltip_lines(
            div()
                .id("digest-published")
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(vm::published_text(digest, now)),
            shared(vm::published_tooltip(digest, now, &tz)),
        ));
        if let Some(author) = vm::author_text(digest) {
            head = head.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(author),
            );
        }
    }
    head = head.child(div().flex_1());

    // Refresh: a spinner while the digest is written, grey with the reason when unusable.
    let tooltip = shared(vm::refresh_tooltip(panel.refresh));
    head = head.child(match panel.refresh {
        vm::Refresh::Ready => icon_button_lines(
            "digest-refresh",
            AppIcon::Refresh,
            tooltip,
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, window, cx| request_digest(shell, window, cx)))
        .into_any_element(),
        vm::Refresh::Running => with_tooltip_lines(
            div()
                .id("digest-refresh")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(ICON_BUTTON))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(spinner("concierge-spinner")),
            tooltip,
        )
        .into_any_element(),
        _ => icon_button_lines(
            "digest-refresh",
            AppIcon::Refresh,
            tooltip,
            IconBtnKind::Ghost,
        )
        .opacity(0.45)
        .cursor_default()
        .into_any_element(),
    });
    if let Some(digest) = panel.digest {
        let key = digest.published_at.to_string();
        head = head.child(
            icon_button(
                "digest-fold",
                if folded {
                    AppIcon::ChevronDown
                } else {
                    AppIcon::ChevronUp
                },
                tr(if folded {
                    "ui.concierge.expand"
                } else {
                    "ui.concierge.collapse"
                }),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::prefs::set_digest_folded(&key, !folded);
                cx.notify();
            })),
        );
    }

    let mut body = div().flex().flex_col().gap_2();
    match panel.digest {
        Some(digest) if !folded => {
            let known = shell.store.tasks.iter().map(|t| t.id.clone()).collect();
            body = body.child(
                TextView::markdown("digest-text", digest.text.clone())
                    .selectable(true)
                    .text_size(px(theme::TEXT_BODY))
                    .on_link_click(open_digest_link(cx.entity().downgrade(), known)),
            );
        }
        Some(_) => {}
        None if panel.refresh == vm::Refresh::Running => {
            body = body.child(muted(tr("ui.concierge.running_line")));
        }
        None => body = body.child(muted(vm::none_text(view, now, &tz))),
    }
    if let Some(failure) = panel.failure {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(vm::failure_text(failure)),
        );
    }
    Some(
        card()
            .id("digest-panel")
            .px_4()
            .py_3()
            .gap_2()
            .child(head)
            .child(body)
            .into_any_element(),
    )
}

// ------------------------------------------------------------------ the settings page

/// Harness chips; `current` is chosen. A harness known to be missing says so below.
fn harness_chips(
    prefix: &'static str,
    harnesses: &[String],
    current: Option<&str>,
    busy: bool,
    pick: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut chips = div().flex().flex_wrap().gap_1p5();
    for name in harnesses {
        let selected = current == Some(name.as_str());
        let mut chip = choice(
            SharedString::from(format!("{prefix}-{name}")),
            harness_label(name),
            selected,
        );
        if !busy && !selected {
            let (name, pick) = (name.clone(), pick.clone());
            chip = chip.on_click(
                cx.listener(move |shell, _, window, cx| pick(shell, name.clone(), window, cx)),
            );
        }
        chips = chips.child(chip);
    }
    let mut column = div().flex().flex_col().gap_1().child(chips);
    if current.is_some_and(harness_check::is_missing) {
        column = column.child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON_SMALL))
                .child(tr("ui.concierge.settings.harness_missing")),
        );
    }
    column
}

fn effort_chips(
    prefix: &'static str,
    current: Option<&str>,
    busy: bool,
    pick: impl Fn(&mut Shell, Option<&'static str>, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut chips = div().flex().flex_wrap().gap_1p5();
    for (ix, effort) in EFFORTS.into_iter().enumerate() {
        let selected = current == effort;
        let mut chip = choice(
            SharedString::from(format!("{prefix}-{ix}")),
            tr(effort_key(effort)),
            selected,
        );
        if !busy && !selected {
            let pick = pick.clone();
            chip = chip
                .on_click(cx.listener(move |shell, _, window, cx| pick(shell, effort, window, cx)));
        }
        chips = chips.child(chip);
    }
    chips
}

/// A label above its control, with an optional help line below.
fn field(label: &'static str, control: impl IntoElement, help: Option<SharedString>) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
        .child(control);
    if let Some(help) = help {
        column = column.child(muted(help));
    }
    column
}

/// The harnesses to choose from, as the agent file spells them (lowercase, once each).
fn harness_names(shell: &Shell) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in viewmodel::chat_harnesses(&shell.store.counters.harnesses) {
        let name = name.to_ascii_lowercase();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// No agent file yet: explain, choose, create.
fn create_card(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.concierge_page;
    let harnesses = harness_names(shell);
    let busy = st.creating;
    let ready = st.draft_harness.is_some() && !busy;
    let mut enable = button(
        "concierge-enable",
        tr(if busy {
            "ui.concierge.settings.enabling"
        } else {
            "ui.concierge.settings.enable"
        }),
        BtnKind::Primary,
    );
    enable = if ready {
        enable.on_click(cx.listener(|shell, _, window, cx| create_agent(shell, window, cx)))
    } else {
        enable.opacity(0.5)
    };
    page_card("ui.concierge.settings.agent")
        .child(muted(tr("ui.concierge.settings.intro")))
        .child(field(
            "ui.concierge.settings.harness",
            harness_chips(
                "concierge-new-harness",
                &harnesses,
                st.draft_harness.as_deref(),
                busy,
                |shell, name, _, cx| {
                    shell.concierge_page.draft_harness = Some(name);
                    cx.notify();
                },
                cx,
            ),
            None,
        ))
        .child(field(
            "ui.concierge.settings.model",
            Input::new(&st.draft_model),
            None,
        ))
        .child(field(
            "ui.concierge.settings.effort",
            effort_chips(
                "concierge-new-effort",
                st.draft_effort.as_deref(),
                busy,
                |shell, effort, _, cx| {
                    shell.concierge_page.draft_effort = effort.map(str::to_owned);
                    cx.notify();
                },
                cx,
            ),
            None,
        ))
        .child(
            div().flex().items_center().gap_3().child(enable).child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(muted(tr("ui.concierge.settings.enable_hint"))),
            ),
        )
}

/// The agent file is there but does not read: say what is wrong, offer the editor.
fn error_card(error: &str, cx: &mut Context<Shell>) -> Div {
    card()
        .p_4()
        .gap_2()
        .bg(c(theme::DANGER_BG))
        .border_color(c(theme::DANGER_BORDER))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::DANGER))
                .child(icon(AppIcon::CircleAlert, ICON))
                .child(tr("ui.concierge.settings.agent_error")),
        )
        .child(mono(error.to_owned()).text_color(c(theme::DANGER)))
        .child(muted(tr("ui.concierge.settings.agent_error_hint")))
        .child(div().flex().child(editor_button(cx)))
}

fn editor_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    icon_button_lines(
        "concierge-open-editor",
        AppIcon::Ide,
        vec![
            tr("ui.concierge.settings.open_editor"),
            tr("ui.concierge.settings.open_editor_hint"),
        ],
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        open_agent_file(shell);
        cx.notify();
    }))
}

fn agent_card(
    shell: &Shell,
    view: &ConciergeView,
    agent: &ConciergeAgent,
    cx: &mut Context<Shell>,
) -> Div {
    let st = &shell.concierge_page;
    let busy = st.saving;
    let harnesses = harness_names(shell);
    let fallbacks: Vec<String> = harnesses
        .iter()
        .filter(|h| **h != agent.harness)
        .cloned()
        .collect();

    // Fallback: none, or another harness.
    let mut fallback = div().flex().flex_wrap().gap_1p5();
    let mut none = choice(
        "concierge-fallback-none",
        tr("ui.concierge.settings.no_fallback"),
        agent.fallback.is_none(),
    );
    if !busy && agent.fallback.is_some() {
        none = none.on_click(cx.listener(|shell, _, window, cx| {
            save_agent(shell, AgentPatch::fallback(None), window, cx)
        }));
    }
    fallback = fallback.child(none);
    for name in &fallbacks {
        let selected = agent.fallback.as_deref() == Some(name.as_str());
        let mut chip = choice(
            SharedString::from(format!("concierge-fallback-{name}")),
            harness_label(name),
            selected,
        );
        if !busy && !selected {
            let name = name.clone();
            chip = chip.on_click(cx.listener(move |shell, _, window, cx| {
                save_agent(shell, AgentPatch::fallback(Some(&name)), window, cx)
            }));
        }
        fallback = fallback.child(chip);
    }

    let model_row = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().flex_1().min_w_0().child(Input::new(&st.model)))
        .child(
            icon_button(
                "concierge-model-save",
                AppIcon::Save,
                tr("ui.concierge.settings.model_save"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                let model = shell.concierge_page.model.read(cx).value().to_string();
                save_agent(shell, AgentPatch::model(&model), window, cx);
            })),
        );

    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .child(section_label(tr("ui.concierge.settings.agent"))),
        )
        .children(view.agent_path.as_ref().map(|_| editor_button(cx)));

    card()
        .p_4()
        .gap_3()
        .child(title)
        .child(field(
            "ui.concierge.settings.harness",
            harness_chips(
                "concierge-harness",
                &harnesses,
                Some(&agent.harness),
                busy,
                |shell, name, window, cx| save_agent(shell, AgentPatch::harness(&name), window, cx),
                cx,
            ),
            None,
        ))
        .child(field("ui.concierge.settings.model", model_row, None))
        .child(field(
            "ui.concierge.settings.effort",
            effort_chips(
                "concierge-effort",
                agent.effort.as_deref(),
                busy,
                |shell, effort, window, cx| {
                    save_agent(shell, AgentPatch::effort(effort), window, cx)
                },
                cx,
            ),
            None,
        ))
        .child(field(
            "ui.concierge.settings.fallback",
            fallback,
            Some(tr("ui.concierge.settings.fallback_hint")),
        ))
}

fn schedule_card(
    st: &ConciergeState,
    settings: &ConciergeSettings,
    cx: &mut Context<Shell>,
) -> Div {
    let busy = st.saving;
    let live = !busy && settings.enabled;
    let mut enabled = toggle("concierge-enabled", settings.enabled, !busy);
    if !busy {
        enabled = enabled.on_click(cx.listener(|shell, _, window, cx| {
            save_settings(shell, window, cx, |s| s.enabled = !s.enabled)
        }));
    }
    let time_row = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(120.)).child(Input::new(&st.time)))
        .child(
            icon_button(
                "concierge-time-save",
                AppIcon::Save,
                tr("ui.concierge.settings.digest_time_save"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                let typed = shell.concierge_page.time.read(cx).value().to_string();
                match normalize_digest_time(&typed) {
                    Some(time) => {
                        shell.concierge_page.time_error = false;
                        shell
                            .concierge_page
                            .time
                            .update(cx, |input, cx| input.set_value(time.clone(), window, cx));
                        save_settings(shell, window, cx, move |s| s.digest_time = time);
                    }
                    None => shell.concierge_page.time_error = true,
                }
                cx.notify();
            })),
        );
    let time_help = if st.time_error {
        div()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::DANGER))
            .child(tr("ui.concierge.settings.digest_time_invalid"))
    } else {
        muted(tr("ui.concierge.settings.digest_time_help"))
    };

    let wakeups = settings.max_wakeups_per_day;
    let minutes = settings.max_wake_minutes;
    let task_wakeups = settings.max_task_wakeups_per_day;
    page_card("ui.concierge.settings.schedule")
        .child(switch_row(
            "ui.concierge.settings.switch",
            "ui.concierge.settings.switch_help",
            enabled,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::MEDIUM)
                                .child(tr("ui.concierge.settings.digest_time")),
                        )
                        .child(time_row),
                )
                .child(time_help),
        )
        .child(stepper_row(
            "ui.concierge.settings.max_wakeups",
            "ui.concierge.settings.max_wakeups_help",
            stepper(
                "concierge-wakeups",
                trn("ui.concierge.settings.max_wakeups_value", wakeups),
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wakeups_per_day = wakeups.saturating_sub(1).max(1)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wakeups_per_day = (wakeups + 1).min(MAX_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.concierge.settings.max_task_wakeups",
            "ui.concierge.settings.max_task_wakeups_help",
            stepper(
                "concierge-task-wakeups",
                if task_wakeups == 0 {
                    tr("ui.concierge.settings.max_task_wakeups_none")
                } else {
                    trn("ui.concierge.settings.max_wakeups_value", task_wakeups)
                },
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_task_wakeups_per_day = task_wakeups.saturating_sub(TASK_WAKEUPS_STEP)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_task_wakeups_per_day =
                            (task_wakeups + TASK_WAKEUPS_STEP).min(MAX_TASK_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.concierge.settings.max_minutes",
            "ui.concierge.settings.max_minutes_help",
            stepper(
                "concierge-minutes",
                trn("ui.concierge.settings.max_minutes_value", minutes),
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wake_minutes = minutes.saturating_sub(1).max(1)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wake_minutes = (minutes + 1).min(MAX_WAKE_MINUTES)
                    })
                },
                cx,
            ),
        ))
}

/// A `label  value` line of the state card.
fn state_line(label: &'static str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_3()
        .min_h(px(24.))
        .child(
            div()
                .w(px(180.))
                .flex_none()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(label)),
        )
        .child(div().flex_1().min_w_0().child(value.into()))
}

fn state_card(view: &ConciergeView) -> Div {
    let now = Timestamp::now();
    let tz = jiff::tz::TimeZone::system();
    let mut state = tr(view.status.label_key()).to_string();
    if let Some(reason) = &view.status_reason {
        state = format!("{state} · {reason}");
    }
    let next = view.next_digest_at.map_or_else(
        || tr("ui.concierge.settings.next_digest_none").to_string(),
        |at| viewmodel::relative_when(at, now, &tz),
    );
    let last = view.last_digest.as_ref().map_or_else(
        || tr("ui.concierge.settings.last_digest_none").to_string(),
        |d| viewmodel::relative_when(d.published_at, now, &tz),
    );
    page_card("ui.concierge.settings.status")
        .child(state_line("ui.concierge.settings.state", state))
        .child(state_line(
            "ui.concierge.settings.wakeups_today",
            trf(
                "ui.concierge.settings.wakeups_today_value",
                &[
                    ("used", view.wakeups_today.to_string()),
                    ("max", view.max_wakeups_per_day.to_string()),
                ],
            ),
        ))
        .child(state_line(
            "ui.concierge.settings.task_wakeups_today",
            if view.max_task_wakeups_per_day == 0 {
                tr("ui.concierge.settings.max_task_wakeups_none")
            } else {
                trf(
                    "ui.concierge.settings.wakeups_today_value",
                    &[
                        ("used", view.task_wakeups_today.to_string()),
                        ("max", view.max_task_wakeups_per_day.to_string()),
                    ],
                )
            },
        ))
        .child(state_line("ui.concierge.settings.next_digest", next))
        .child(state_line("ui.concierge.settings.last_digest", last))
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.concierge_page;
    let status: Option<Div> = if st.saving || st.creating {
        Some(muted(tr("ui.concierge.settings.saving")))
    } else {
        match &st.status {
            Some(Ok(())) => Some(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(theme::SUCCESS_TEXT))
                    .child(tr("ui.concierge.settings.saved")),
            ),
            Some(Err(e)) => Some(
                div()
                    .min_w_0()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(theme::DANGER))
                    .child(e.clone()),
            ),
            None => None,
        }
    };
    let mut title = div()
        .flex()
        .items_baseline()
        .gap_3()
        .child(page_title(tr("ui.concierge.settings.title")));
    if let Some(status) = status {
        title = title.child(status);
    }
    let mut page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(title)
        .child(muted(tr("ui.concierge.settings.subtitle")));

    match shell.store.concierge.clone() {
        None if shell.concierge_page.loading => {
            page = page.child(empty_state(tr("ui.concierge.settings.loading")))
        }
        None => {
            page = page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(muted(tr("ui.concierge.settings.unavailable")))
                    .child(
                        button("concierge-reload", tr("ui.service.retry"), BtnKind::Primary)
                            .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
            )
        }
        Some(view) if !view.agent_exists => page = page.child(create_card(shell, cx)),
        Some(view) => {
            if let Some(error) = &view.agent_error {
                page = page.child(error_card(error, cx));
            }
            if shell.concierge_page.conflict {
                page = page.child(
                    div().flex().items_center().gap_3().child(
                        button(
                            "concierge-conflict-reload",
                            tr("ui.concierge.settings.reload"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
                );
            }
            if let Some(settings) = shell.concierge_page.settings.clone() {
                page = page.child(schedule_card(&shell.concierge_page, &settings, cx));
            }
            if let Some(agent) = view.agent.clone() {
                page = page.child(agent_card(shell, &view, &agent, cx));
            }
            page = page.child(state_card(&view));
        }
    }
    div()
        .id("concierge-settings")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}
