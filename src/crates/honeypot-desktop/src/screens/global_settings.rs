//! Machine settings (one per machine, not per project): the service and its root folder, the
//! data folder, the language, the notification switches and the harnesses (health and limits).
//!
//! Every change is saved at once (`PUT /settings`) and the result shows next to the title. A new
//! root folder needs a restart of the service: the page says so and offers it.

use std::path::PathBuf;

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::onboarding;
use crate::service_process::ServiceState;
use crate::setup::{self, SetupError};
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{LANGUAGES, tr, trf, trn};
use honeypot_ui::theme::{self, c};

/// Highest limit the steppers offer.
const MAX_LIMIT: u32 = 32;
/// Step of the long-wait delay, in minutes.
const LONG_WAIT_STEP: u32 = 5;

#[derive(Default)]
pub struct GlobalSettingsState {
    pub view: Option<GlobalSettings>,
    pub health: Option<Vec<HarnessHealth>>,
    loading: bool,
    checking: bool,
    saving: bool,
    /// Result of the last save: `Ok` shows "Saved", `Err` the reason.
    status: Option<Result<(), String>>,
    /// Why the chosen root folder was refused.
    root_error: Option<String>,
}

/// Runs a client call off the UI thread; `done` gets the result back on it. Unlike
/// `Shell::call`, errors stay on this page instead of the banner.
pub(crate) fn run<T: Send + 'static>(
    shell: &Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, ClientResult<T>, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = shell.store.client.clone();
    let running = cx
        .background_executor()
        .spawn(async move { job(client.as_ref()) });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            done(shell, result, window, cx);
            cx.notify();
        });
    })
    .detach();
}

/// Reads the settings (and the harness health the first time).
pub fn load(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.global.loading {
        return;
    }
    shell.global.loading = true;
    run(
        shell,
        window,
        cx,
        |client| client.global_settings(),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.loading = false;
            match result {
                Ok(view) => st.view = Some(view),
                Err(e) => st.status = Some(Err(e.to_string())),
            }
        },
    );
}

fn check_harnesses(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.global.checking {
        return;
    }
    shell.global.checking = true;
    run(
        shell,
        window,
        cx,
        |client| client.harness_health(),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.checking = false;
            match result {
                Ok(health) => st.health = Some(health),
                Err(e) => st.status = Some(Err(e.to_string())),
            }
        },
    );
}

/// Saves the settings changed by `change`.
fn save(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
    change: impl FnOnce(&mut MachineSettings),
) {
    let Some(view) = &shell.global.view else {
        return;
    };
    let mut settings = view.settings.clone();
    change(&mut settings);
    shell.global.saving = true;
    shell.global.status = None;
    run(
        shell,
        window,
        cx,
        move |client| client.save_global_settings(settings),
        |shell, result, _, _| {
            let st = &mut shell.global;
            st.saving = false;
            st.status = Some(match result {
                Ok(view) => {
                    st.view = Some(view);
                    Ok(())
                }
                Err(e) => Err(e.to_string()),
            });
        },
    );
}

/// The language: saved, then applied to the whole UI. `None` follows the system.
fn set_language(
    shell: &mut Shell,
    code: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    save(shell, window, cx, |s| s.language = code.map(str::to_owned));
    let applied = code
        .map(str::to_owned)
        .unwrap_or_else(honeypot_i18n::detect_locale);
    shell.set_language(&applied, window, cx);
}

/// "Change…": pick a folder, check it (an empty folder gets a new root folder), save it.
fn change_root(window: &mut Window, cx: &mut Context<Shell>) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr("ui.onboarding.pick")),
    });
    cx.spawn_in(window, async move |this, cx| {
        let Ok(Ok(Some(paths))) = chosen.await else {
            return;
        };
        let Some(path) = paths.into_iter().next() else {
            return;
        };
        let _ = this.update_in(cx, |shell, window, cx| {
            match root_for(&path, shell.service.is_live()) {
                Ok(root) => {
                    shell.global.root_error = None;
                    save(shell, window, cx, |s| s.root = Some(root));
                }
                Err(e) => shell.global.root_error = Some(e.message()),
            }
            cx.notify();
        });
    })
    .detach();
}

/// The folder chosen as the new root: a root folder as is, an empty folder once scaffolded.
fn root_for(path: &std::path::Path, live: bool) -> Result<PathBuf, SetupError> {
    let text = path.display().to_string();
    match setup::check_existing(&text) {
        Ok(root) => Ok(root),
        Err(SetupError::NotARoot(_)) if live && setup::new_root_in(path) == path => {
            setup::create(&text)
        }
        Err(SetupError::NotARoot(_)) if !live => Ok(path.to_path_buf()),
        Err(e) => Err(e),
    }
}

pub(crate) fn page_card(label: &'static str) -> Div {
    card().p_4().gap_3().child(section_label(tr(label)))
}

pub(crate) fn row(label: impl Into<SharedString>) -> Div {
    div().flex().items_center().gap_3().min_h(px(32.)).child(
        div()
            .w(px(180.))
            .flex_none()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(label.into()),
    )
}

pub(crate) fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::MONO)
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// An on/off switch. Disabled while a save is on its way.
pub(crate) fn toggle(id: impl Into<ElementId>, on: bool, enabled: bool) -> Stateful<Div> {
    let track = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .bg(c(if on {
            // Neutral: the accent is kept for "your turn".
            theme::TEXT
        } else {
            theme::BORDER_STRONG
        }))
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(c(theme::SURFACE))
                .shadow_sm(),
        );
    let track = if on { track.justify_end() } else { track };
    if enabled {
        focusable(track).cursor_pointer().hover(|s| s.opacity(0.85))
    } else {
        track.opacity(0.5)
    }
}

/// `−  value  +`. The caller adds the clicks on `{id}-minus` and `{id}-plus`.
pub(crate) fn stepper(
    id: &str,
    value: SharedString,
    enabled: bool,
    minus: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    plus: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let side = |suffix: &str, label: &'static str| {
        let b = button(
            SharedString::from(format!("{id}-{suffix}")),
            label,
            BtnKind::Secondary,
        )
        .w(px(32.))
        .px_0();
        if enabled { b } else { b.opacity(0.5) }
    };
    let mut minus_btn = side("minus", "−");
    let mut plus_btn = side("plus", "+");
    if enabled {
        minus_btn =
            minus_btn.on_click(cx.listener(move |shell, _, window, cx| minus(shell, window, cx)));
        plus_btn =
            plus_btn.on_click(cx.listener(move |shell, _, window, cx| plus(shell, window, cx)));
    }
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(minus_btn)
        .child(
            div()
                .min_w(px(96.))
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
        .child(plus_btn)
}

fn limit_text(limit: Option<u32>) -> SharedString {
    match limit {
        Some(n) => trn("ui.global.limit.n", n),
        None => tr("ui.global.limit.none"),
    }
}

/// One more, from "no limit" to 1.
fn more(limit: Option<u32>) -> Option<u32> {
    Some(limit.map_or(1, |n| (n + 1).min(MAX_LIMIT)))
}

/// One less, from 1 to "no limit".
fn less(limit: Option<u32>) -> Option<u32> {
    limit.and_then(|n| (n > 1).then(|| n - 1))
}

pub(crate) fn harness_label(harness: &str) -> SharedString {
    // Product names: not translated.
    match harness {
        "claude" => "Claude Code".into(),
        "codex" => "Codex".into(),
        other => other.to_owned().into(),
    }
}

fn service_card(shell: &Shell, view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let state = shell.service.state();
    let state_text = match &state {
        ServiceState::Running { managed: true } => tr("ui.global.service.managed"),
        ServiceState::Running { managed: false } => tr("ui.global.service.external"),
        ServiceState::Connecting => tr("ui.service.connecting"),
        ServiceState::NeedsRoot => tr("ui.service.needs_root"),
        ServiceState::Failed(f) => onboarding::failure_text(f).into(),
    };
    let root_name = view
        .active_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| view.active_root.display().to_string());
    let overridden = view.root_source == RootSource::Override;

    let mut change = button(
        "global-root-change",
        tr("ui.global.root.change"),
        BtnKind::Secondary,
    );
    if overridden || busy {
        change = change.opacity(0.5);
    } else {
        change = change.on_click(cx.listener(|_, _, window, cx| change_root(window, cx)));
    }
    let data_dir = view.data_dir.clone();
    let mut card = page_card("ui.global.service")
        .child(
            row(tr("ui.global.service.state"))
                .child(onboarding::service_chip_content(shell))
                .child(muted(state_text)),
        )
        .child(
            row(tr("ui.global.root"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(root_name))
                        .child(mono(view.active_root.display().to_string())),
                )
                .child(change),
        );
    if overridden {
        card = card.child(muted(tr("ui.global.root.overridden")));
    }
    if let Some(error) = &shell.global.root_error {
        card = card.child(
            div()
                .text_color(c(theme::DANGER))
                .text_size(px(theme::TEXT_SECONDARY))
                .child(error.clone()),
        );
    }
    if view.restart_required {
        let saved = view
            .settings
            .root
            .as_ref()
            .map(|r| r.display().to_string())
            .unwrap_or_default();
        let restarting = matches!(state, ServiceState::Connecting);
        let mut restart = button(
            "global-restart",
            tr("ui.global.restart.action"),
            BtnKind::Primary,
        );
        restart = if restarting {
            restart.opacity(0.5)
        } else {
            restart.on_click(cx.listener(|shell, _, _, cx| {
                shell.service.restart();
                cx.notify();
            }))
        };
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded(theme::radius_small())
                .bg(theme::accent_soft())
                .border_1()
                .border_color(c(theme::ACCENT))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                                .child(tr("ui.global.restart.title")),
                        )
                        .child(mono(trf("ui.global.restart.detail", &[("path", saved)]))),
                )
                .child(restart),
        );
    }
    card.child(
        row(tr("ui.global.data_dir"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(mono(view.data_dir.display().to_string())),
            )
            .child(
                button("global-data-open", tr("ui.global.open"), BtnKind::Secondary)
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_with_system(&data_dir))),
            ),
    )
}

fn language_card(view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let current = view.settings.language.clone();
    let mut choices = div().flex().gap_2();
    let mut options: Vec<(Option<&'static str>, SharedString)> =
        vec![(None, tr("ui.global.language.system"))];
    options.extend(
        LANGUAGES
            .iter()
            .map(|(code, label)| (Some(*code), SharedString::from(*label))),
    );
    for (code, label) in options {
        let selected = current.as_deref() == code;
        let mut item = choice(
            SharedString::from(format!("lang-{}", code.unwrap_or("system"))),
            label,
            selected,
        );
        if !busy && !selected {
            item = item.on_click(
                cx.listener(move |shell, _, window, cx| set_language(shell, code, window, cx)),
            );
        }
        choices = choices.child(item);
    }
    page_card("ui.global.language")
        .child(choices)
        .child(muted(tr("ui.global.language.help")))
}

fn notifications_card(view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let n = view.settings.notifications;
    type Flip = fn(&mut NotificationSettings);
    let switches: [(&str, &str, &str, bool, Flip); 5] = [
        (
            "approval",
            "ui.global.notify.approval",
            "ui.global.notify.approval_help",
            n.approval,
            |n| n.approval = !n.approval,
        ),
        (
            "question",
            "ui.global.notify.question",
            "ui.global.notify.question_help",
            n.question,
            |n| n.question = !n.question,
        ),
        (
            "review",
            "ui.global.notify.review",
            "ui.global.notify.review_help",
            n.review,
            |n| n.review = !n.review,
        ),
        (
            "finished",
            "ui.global.notify.finished",
            "ui.global.notify.finished_help",
            n.finished,
            |n| n.finished = !n.finished,
        ),
        (
            "stalled",
            "ui.global.notify.stalled",
            "ui.global.notify.stalled_help",
            n.stalled,
            |n| n.stalled = !n.stalled,
        ),
    ];
    let mut card = page_card("ui.global.notifications");
    for (id, label, help, on, flip) in switches {
        let mut switch = toggle(SharedString::from(format!("notify-{id}")), on, !busy);
        if !busy {
            switch = switch.on_click(cx.listener(move |shell, _, window, cx| {
                save(shell, window, cx, |s| flip(&mut s.notifications));
            }));
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
                        .child(muted(tr(help))),
                )
                .child(switch),
        );
    }
    card
}

/// Bounds and step of the stall thresholds (the service validates them again).
const NO_PROGRESS_STEP: u32 = 5;
const NO_PROGRESS_RANGE: (u32, u32) = (NO_PROGRESS_STEP, honeypot_store::MAX_NO_PROGRESS_MINUTES);
const REPEATED_ERROR_RANGE: (u32, u32) = (2, honeypot_store::MAX_REPEATED_ERROR_COUNT);
const HUMAN_WAIT_RANGE: (u32, u32) = (1, honeypot_store::MAX_HUMAN_WAIT_HOURS);

/// `value` moved one `step` up or down, kept inside `range`.
fn nudge(value: u32, up: bool, step: u32, range: (u32, u32)) -> u32 {
    let moved = if up {
        value.saturating_add(step)
    } else {
        value.saturating_sub(step)
    };
    moved.clamp(range.0, range.1)
}

/// A labelled switch row with its help line.
pub(crate) fn switch_row(label: &'static str, help: &'static str, switch: Stateful<Div>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
                .child(muted(tr(help))),
        )
        .child(switch)
}

/// A labelled stepper row with its help line.
pub(crate) fn stepper_row(label: &'static str, help: &'static str, stepper: Div) -> Div {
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
                        .child(tr(label)),
                )
                .child(stepper),
        )
        .child(muted(tr(help)))
}

/// The stall rules (spec §17): on or off, and the four thresholds. Saved at once like the
/// rest of the page; a value the service refuses shows next to the title.
fn stall_card(view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let s = view.settings.stall_alerts;
    let mut enabled = toggle("stall-enabled", s.enabled, !busy);
    let mut loop_near = toggle("stall-loop-near-max", s.loop_near_max, !busy && s.enabled);
    if !busy {
        enabled = enabled.on_click(cx.listener(|shell, _, window, cx| {
            save(shell, window, cx, |s| {
                s.stall_alerts.enabled = !s.stall_alerts.enabled
            });
        }));
        if s.enabled {
            loop_near = loop_near.on_click(cx.listener(|shell, _, window, cx| {
                save(shell, window, cx, |s| {
                    s.stall_alerts.loop_near_max = !s.stall_alerts.loop_near_max
                });
            }));
        }
    }
    let live = !busy && s.enabled;
    let minutes = s.no_progress_minutes;
    let count = s.repeated_error_count;
    let hours = s.human_wait_hours;
    page_card("ui.global.stall")
        .child(switch_row(
            "ui.global.stall.enabled",
            "ui.global.stall.enabled_help",
            enabled,
        ))
        .child(stepper_row(
            "ui.global.stall.no_progress",
            "ui.global.stall.no_progress_help",
            stepper(
                "stall-no-progress",
                trn("ui.global.stall.no_progress_value", minutes),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.no_progress_minutes =
                            nudge(minutes, false, NO_PROGRESS_STEP, NO_PROGRESS_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.no_progress_minutes =
                            nudge(minutes, true, NO_PROGRESS_STEP, NO_PROGRESS_RANGE)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.global.stall.repeated_error",
            "ui.global.stall.repeated_error_help",
            stepper(
                "stall-repeated-error",
                trn("ui.global.stall.repeated_error_value", count),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.repeated_error_count =
                            nudge(count, false, 1, REPEATED_ERROR_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.repeated_error_count =
                            nudge(count, true, 1, REPEATED_ERROR_RANGE)
                    })
                },
                cx,
            ),
        ))
        .child(switch_row(
            "ui.global.stall.loop_near_max",
            "ui.global.stall.loop_near_max_help",
            loop_near,
        ))
        .child(stepper_row(
            "ui.global.stall.human_wait",
            "ui.global.stall.human_wait_help",
            stepper(
                "stall-human-wait",
                trn("ui.global.stall.human_wait_value", hours),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.human_wait_hours = nudge(hours, false, 1, HUMAN_WAIT_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.human_wait_hours = nudge(hours, true, 1, HUMAN_WAIT_RANGE)
                    })
                },
                cx,
            ),
        ))
}

fn health_row(h: &HarnessHealth) -> Div {
    let (color, state): (u32, SharedString) = match (h.installed, h.logged_in) {
        (false, _) => (
            theme::DANGER,
            trf(
                "ui.global.health.missing",
                &[("program", h.program.clone())],
            ),
        ),
        (true, Some(false)) => (theme::ACCENT, tr("ui.global.health.logged_out")),
        (true, None) => (theme::SUCCESS, tr("ui.global.health.unknown_login")),
        (true, Some(true)) => (theme::SUCCESS, tr("ui.global.health.ready")),
    };
    let mut info = div().flex().flex_col().flex_1().min_w_0().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(harness_label(&h.harness)),
            )
            .child(muted(state)),
    );
    let detail = match (&h.version, &h.path) {
        (Some(v), Some(p)) => Some(format!("{v} · {}", p.display())),
        (None, Some(p)) => Some(p.display().to_string()),
        (Some(v), None) => Some(v.clone()),
        (None, None) => None,
    };
    if let Some(detail) = detail {
        info = info.child(mono(detail));
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(status_dot(Some(color)))
        .child(info)
}

fn harnesses_card(
    shell: &Shell,
    view: &GlobalSettings,
    busy: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let checking = shell.global.checking;
    let mut check = button(
        "global-check",
        if checking {
            tr("ui.global.health.checking")
        } else {
            tr("ui.global.health.check")
        },
        BtnKind::Ghost,
    );
    check = if checking {
        check.opacity(0.6)
    } else {
        check.on_click(cx.listener(|shell, _, window, cx| check_harnesses(shell, window, cx)))
    };
    let mut card = card().p_4().gap_3().child(
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(section_label(tr("ui.global.harnesses"))),
            )
            .child(check),
    );
    match &shell.global.health {
        None => card = card.child(muted(tr("ui.global.health.checking"))),
        Some(list) => {
            for h in list {
                let key = h.harness.clone();
                let limit = view.settings.harness_limits.per_harness.get(&key).copied();
                let (k1, k2) = (key.clone(), key.clone());
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(health_row(h).flex_1())
                        .child(stepper(
                            &format!("limit-{key}"),
                            limit_text(limit),
                            !busy,
                            move |shell, window, cx| {
                                let k = k1.clone();
                                save(shell, window, cx, move |s| set_limit(s, &k, less(limit)))
                            },
                            move |shell, window, cx| {
                                let k = k2.clone();
                                save(shell, window, cx, move |s| set_limit(s, &k, more(limit)))
                            },
                            cx,
                        )),
                );
            }
        }
    }
    let total = view.settings.harness_limits.total;
    let wait = view.settings.long_wait_minutes;
    card.child(div().h(px(1.)).bg(c(theme::BORDER)))
        .child(
            row(tr("ui.global.limit.total"))
                .child(div().flex_1())
                .child(stepper(
                    "limit-total",
                    limit_text(total),
                    !busy,
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.harness_limits.total = less(total)
                        })
                    },
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.harness_limits.total = more(total)
                        })
                    },
                    cx,
                )),
        )
        .child(muted(tr("ui.global.limit.help")))
        .child(
            row(tr("ui.global.long_wait"))
                .child(div().flex_1())
                .child(stepper(
                    "long-wait",
                    match wait {
                        Some(m) => trn("ui.global.long_wait.minutes", m),
                        None => tr("ui.global.long_wait.off"),
                    },
                    !busy,
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.long_wait_minutes =
                                wait.and_then(|m| (m > LONG_WAIT_STEP).then(|| m - LONG_WAIT_STEP))
                        })
                    },
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.long_wait_minutes = Some(wait.map_or(LONG_WAIT_STEP, |m| {
                                (m + LONG_WAIT_STEP).min(honeypot_store::MAX_LONG_WAIT_MINUTES)
                            }))
                        })
                    },
                    cx,
                )),
        )
        .child(muted(tr("ui.global.long_wait.help")))
}

fn set_limit(settings: &mut MachineSettings, harness: &str, limit: Option<u32>) {
    let per = &mut settings.harness_limits.per_harness;
    match limit {
        Some(n) => {
            per.insert(harness.to_owned(), n);
        }
        None => {
            per.remove(harness);
        }
    }
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    if shell.global.health.is_none() && !shell.global.checking {
        check_harnesses(shell, window, cx);
    }
    let st = &shell.global;
    let status: Option<Div> = if st.saving {
        Some(muted(tr("ui.global.saving")))
    } else {
        match &st.status {
            Some(Ok(())) => Some(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(theme::SUCCESS_TEXT))
                    .child(tr("ui.global.saved")),
            ),
            Some(Err(e)) => Some(
                div()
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
        .child(page_title(tr("ui.global.title")));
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
        .child(muted(tr("ui.global.subtitle")));

    match shell.global.view.clone() {
        None if shell.global.loading => page = page.child(empty_state(tr("ui.global.loading"))),
        None => {
            page = page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(muted(tr("ui.global.unavailable")))
                    .child(
                        button("global-reload", tr("ui.service.retry"), BtnKind::Primary)
                            .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
            )
        }
        Some(view) => {
            let busy = shell.global.saving;
            page = page
                .child(service_card(shell, &view, busy, cx))
                .child(language_card(&view, busy, cx))
                .child(notifications_card(&view, busy, cx))
                .child(stall_card(&view, busy, cx))
                .child(harnesses_card(shell, &view, busy, cx));
        }
    }
    div()
        .id("global-settings")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: `gpui_kit::*` brings a `test` attribute of its own.
    use super::{MAX_LIMIT, MachineSettings, SetupError, less, more, root_for, set_limit};

    #[test]
    fn limits_step_through_no_limit() {
        assert_eq!(more(None), Some(1));
        assert_eq!(more(Some(MAX_LIMIT)), Some(MAX_LIMIT));
        assert_eq!(less(Some(1)), None);
        assert_eq!(less(Some(3)), Some(2));
        assert_eq!(less(None), None);
        let mut s = MachineSettings::default();
        set_limit(&mut s, "claude", Some(2));
        assert_eq!(s.harness_limits.per_harness["claude"], 2);
        set_limit(&mut s, "claude", None);
        assert!(s.harness_limits.per_harness.is_empty());
    }

    #[test]
    fn a_new_root_must_be_a_root_folder_or_empty() {
        let dir = tempfile::tempdir().unwrap();
        let full = dir.path().join("full");
        std::fs::create_dir_all(full.join("notes")).unwrap();
        assert!(matches!(
            root_for(&full, true),
            Err(SetupError::NotARoot(_))
        ));
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        assert_eq!(root_for(&empty, true), Ok(empty.clone()));
        assert!(empty.join("agents").is_dir());
        assert_eq!(root_for(&empty, true), Ok(empty));
    }
}
