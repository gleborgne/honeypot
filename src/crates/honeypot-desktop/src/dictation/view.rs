//! The microphone button of a field, and the sign that the app listens.

use gpui_kit::component::input::AnyInputState;
use gpui_kit::*;

use super::{Phase, Target, Trouble, field, problem_key, stop, toggle};
use crate::app::{Route, Shell};
use crate::screens::{new_task, shortcuts};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// The space above the sign: it stays under the header, away from the text being written.
const FROM_TOP: f32 = 64.;

/// The microphone button of `field`, beside its other tools.
pub fn button(
    id: impl Into<ElementId>,
    field: impl Into<AnyInputState>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let field = field.into();
    let on = is_on(&field, cx);
    let (icon, lines) = says(on);
    let button = if on {
        icon_button_lines(id, icon, lines, IconBtnKind::Danger)
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
    } else {
        icon_button_lines(id, icon, lines, IconBtnKind::Ghost)
    };
    pressed(button, field, cx)
}

/// The same, as large as the buttons of a message box.
pub fn large_button(
    id: impl Into<ElementId>,
    field: impl Into<AnyInputState>,
    side: Pixels,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let field = field.into();
    let on = is_on(&field, cx);
    let (icon, lines) = says(on);
    let kind = if on {
        SquareKind::Danger
    } else {
        SquareKind::Ghost
    };
    let button = square_button(id, icon, lines, kind).size(side);
    pressed(button, field, cx)
}

/// Whether `field` is the one being written in. It is on screen, since its button is drawn.
fn is_on(field: &AnyInputState, cx: &mut App) -> bool {
    let target = cx.default_global::<Target>();
    let on = target.field.as_ref() == Some(field);
    target.drawn |= on;
    on
}

fn says(on: bool) -> (AppIcon, Vec<SharedString>) {
    let (icon, key) = if on {
        (AppIcon::Stop, "ui.dictation.stop")
    } else {
        (AppIcon::Mic, "ui.dictation.start")
    };
    let lines = std::iter::once(tr(key)).chain(shortcuts::saved_label("dictate"));
    (icon, lines.collect())
}

fn pressed(button: Stateful<Div>, field: AnyInputState, cx: &mut Context<Shell>) -> Stateful<Div> {
    if !field::accepts(&field, cx) {
        return disabled(button);
    }
    button.on_click(cx.listener(move |shell, _, window, cx| {
        // The box around may take the click to give the keyboard to its field.
        cx.stop_propagation();
        toggle(shell, field.clone(), window, cx);
    }))
}

/// Over the page while the microphone is open, or when it cannot be.
pub fn sign(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let st = &shell.dictation;
    let content = match (&st.trouble, &st.current) {
        (Some(trouble), _) => trouble_line(trouble, cx),
        (None, Some(current)) => {
            let listening = current.phase == Phase::Listening;
            let key = match current.phase {
                Phase::Opening => "ui.dictation.opening",
                Phase::Listening => "ui.dictation.listening",
                Phase::Ending => "ui.dictation.ending",
            };
            let mut line = line();
            line = if listening {
                line.child(icon_colored(AppIcon::Mic, ICON, theme::DANGER))
            } else {
                line.child(spinner("dictation-busy"))
            };
            line = line.child(tr(key));
            if listening {
                let level = progress_bar(st.level, theme::SUCCESS).w(px(64.));
                line = line.child(level);
            }
            line.children((current.phase != Phase::Ending).then(|| {
                icon_button(
                    "dictation-stop",
                    AppIcon::Stop,
                    tr("ui.dictation.stop"),
                    IconBtnKind::Danger,
                )
                .on_click(cx.listener(|shell, _, _, cx| {
                    stop(shell);
                    cx.notify();
                }))
            }))
        }
        (None, None) => return None,
    };
    Some(
        div()
            .absolute()
            .top(px(FROM_TOP))
            .left_0()
            .right_0()
            .px_4()
            .flex()
            .justify_center()
            .child(
                content
                    .id("dictation-sign")
                    .occlude()
                    .role(Role::Status)
                    .shadow(theme::shadow_floating()),
            ),
    )
}

fn line() -> Div {
    div()
        .flex()
        .items_center()
        .gap_2p5()
        .min_w_0()
        .min_h(px(44.))
        .pl_4()
        .pr_2()
        .py_1p5()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_section())
        .text_size(theme::text_secondary())
}

fn trouble_line(trouble: &Trouble, cx: &mut Context<Shell>) -> Div {
    let (key, detail) = match trouble {
        Trouble::NoModel => ("ui.dictation.no_model", None),
        Trouble::Failed(problem, detail) => (problem_key(*problem), Some(detail)),
    };
    // What the program said, for whoever looks for the cause.
    let detail = detail.filter(|detail| !detail.is_empty());
    let text = div().id("dictation-trouble").min_w_0().child(tr(key));
    let text = match detail {
        Some(detail) => with_tooltip(text, detail.clone()),
        None => text,
    };
    let settings = honeypot_ui::components::button(
        "dictation-settings",
        tr(match trouble {
            Trouble::NoModel => "ui.dictation.choose_model",
            Trouble::Failed(..) => "ui.dictation.settings",
        }),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, window, cx| open_settings(shell, window, cx)));
    let close = icon_button(
        "dictation-close",
        AppIcon::Close,
        tr("ui.icons.close"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        shell.dictation.trouble = None;
        cx.notify();
    }));
    line()
        .child(icon_colored(AppIcon::CircleAlert, ICON, theme::DANGER))
        .child(text)
        .child(settings)
        .child(close)
}

/// The dialogs that hold a field are put away with their words.
fn open_settings(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.dictation.trouble = None;
    new_task::close(shell);
    if !shell.points.docked() {
        shell.points.close();
    }
    shell.go(Route::Dictation, window, cx);
    cx.notify();
}
