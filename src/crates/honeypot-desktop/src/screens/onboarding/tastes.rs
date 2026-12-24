//! Step 4 of the guide: the look of the app, when it calls the person and when it starts.

use gpui_kit::*;

use super::steps::frame;
use super::{Step, back, footer, go, heading, onward, spacer};
use crate::app::Shell;
use crate::appearance;
use crate::notify::{Notifier, OsNotifier, Toast};
use crate::quiet;
use crate::screens::appearance::picture;
use crate::screens::global_settings::{save, toggle};
use crate::screens::startup_switch::startup_switch;
use honeypot_client::NotificationSettings;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::Theme;

/// The notification sent to try.
#[derive(Default)]
pub(super) struct Tried(Option<Result<(), SharedString>>);

/// What is set, or the defaults until the service gave it.
fn notifications(shell: &Shell) -> NotificationSettings {
    let view = shell.global.view.as_ref();
    view.map(|v| v.settings.notifications).unwrap_or_default()
}

/// One of the cases where an agent waits for the person.
fn needs_you(n: &NotificationSettings) -> bool {
    n.approval || n.question || n.review || n.stalled
}

fn look(choice: &Appearance) -> SharedString {
    tr(match choice {
        Appearance::System => "ui.appearance.system",
        Appearance::Light => "ui.appearance.light",
        Appearance::Dark => "ui.appearance.dark",
        Appearance::Imported(_) => "ui.guide.tastes.own_theme",
    })
}

pub(super) fn summary(shell: &Shell, cx: &App) -> SharedString {
    let n = notifications(shell);
    let key = if needs_you(&n) || n.finished {
        "ui.guide.tastes.summary_on"
    } else {
        "ui.guide.tastes.summary_off"
    };
    trf(key, &[("look", look(&appearance::chosen(cx)).to_string())])
}

fn send_one(window: &mut Window, cx: &mut Context<Shell>) {
    let toast = Toast {
        title: tr("ui.guide.tastes.sample_title").into(),
        body: tr("ui.guide.tastes.sample_body").into(),
    };
    // The system may take its time to answer.
    let sent = cx.background_executor().spawn(async move {
        if quiet::is_on() {
            return Ok(());
        }
        OsNotifier.show(&toast)
    });
    cx.spawn_in(window, async move |this, cx| {
        let sent = sent.await;
        let _ = this.update(cx, |shell, cx| {
            shell.startup.tastes.0 = Some(sent.map_err(SharedString::from));
            cx.notify();
        });
    })
    .detach();
}

pub(super) fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let content = div()
        .child(heading(
            tr("ui.guide.tastes.title"),
            tr("ui.guide.tastes.lead"),
        ))
        .child(looks(cx))
        .child(calls(shell, cx))
        .children(startup_switch(cx).map(|switch| {
            part("ui.guide.tastes.startup").child(card().px_4().py_3().child(switch))
        }));
    let next = onward(tr("ui.guide.next"), BtnKind::Primary)
        .on_click(cx.listener(|shell, _, _, cx| go(shell, Step::Ready, cx)));
    let foot = footer()
        .child(back(Step::Projects, cx))
        .child(spacer())
        .child(next);
    frame(shell, content, foot, window, cx)
}

fn part(title: &str) -> Div {
    div().flex().flex_col().gap_3().child(
        div()
            .text_size(theme::text_heading())
            .font_weight(FontWeight::SEMIBOLD)
            .child(tr(title)),
    )
}

fn looks(cx: &mut Context<Shell>) -> Div {
    let chosen = appearance::chosen(cx);
    let tiles = [
        (Appearance::System, None),
        (Appearance::Light, Some(Theme::light())),
        (Appearance::Dark, Some(Theme::dark())),
    ];
    let mut row = div().flex().flex_wrap().gap_3();
    for (choice, theme) in tiles {
        let on = choice == chosen;
        let name = look(&choice);
        let mark = if on {
            AppIcon::CircleCheck
        } else {
            AppIcon::CircleTodo
        };
        let tile = focusable(
            div()
                .id(SharedString::from(format!("guide-look-{choice:?}")))
                .flex()
                .flex_col()
                .gap_2()
                .w(px(200.))
                .p_2()
                .rounded(theme::radius())
                .border_1()
                .border_color(c(if on { theme::TEXT } else { theme::BORDER }))
                .cursor_pointer()
                .role(Role::RadioButton)
                .aria_label(name.clone())
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .hover(|s| s.bg(c(theme::SURFACE_SOFT))),
        )
        .child(picture(theme.as_ref()))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_1()
                .font_weight(FontWeight::MEDIUM)
                .child(icon(mark, ICON))
                .child(name),
        );
        row = row.child(tile.on_click(cx.listener(move |_, _, window, cx| {
            appearance::choose(choice.clone(), window, cx);
            cx.notify();
        })));
    }
    part("ui.guide.tastes.look").child(row)
}

fn calls(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let n = notifications(shell);
    let known = shell.global.view.is_some();
    type Flip = fn(&mut NotificationSettings, bool);
    let switches: [(&str, &str, bool, Flip); 2] = [
        (
            "guide-call-needs-you",
            "ui.guide.tastes.needs_you",
            needs_you(&n),
            |n, on| {
                n.approval = on;
                n.question = on;
                n.review = on;
                n.stalled = on;
            },
        ),
        (
            "guide-call-finished",
            "ui.guide.tastes.finished",
            n.finished,
            |n, on| n.finished = on,
        ),
    ];
    let mut rows = card().flex_1().min_w(px(300.));
    for (place, (id, label, on, flip)) in switches.into_iter().enumerate() {
        let switch = toggle(id, on, known)
            .role(Role::Switch)
            .aria_label(tr(label))
            .aria_toggled(if on { Toggled::True } else { Toggled::False });
        let switch = if known {
            switch.on_click(cx.listener(move |shell, _, window, cx| {
                save(shell, window, cx, |s| flip(&mut s.notifications, !on));
            }))
        } else {
            switch
        };
        let row = div()
            .flex()
            .items_center()
            .gap_3()
            .min_h(px(52.))
            .px_4()
            .child(div().flex_1().min_w_0().child(tr(label)))
            .child(switch);
        rows = rows.child(if place > 0 {
            row.border_t_1().border_color(c(theme::BORDER))
        } else {
            row
        });
    }
    part("ui.guide.tastes.calls")
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap_4()
                .child(rows)
                .child(sample()),
        )
        .child(trial(shell, cx))
}

/// What a notification looks like.
fn sample() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(320.))
        .p_3()
        .rounded(theme::radius())
        .bg(c(theme::INVERSE))
        .text_color(c(theme::ON_INVERSE))
        .shadow(theme::shadow_raised())
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_meta())
                .text_color(c(theme::INVERSE_MUTED))
                .child(img(honeypot_ui::logo::header_logo()).size(px(16.)))
                .child("HoneyPot"),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.guide.tastes.sample_title")),
        )
        .child(
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::INVERSE_MUTED))
                .child(tr("ui.guide.tastes.sample_body")),
        )
}

fn trial(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let send = button_with_icon(
        "guide-try-notification",
        AppIcon::Bell,
        tr("ui.guide.tastes.try"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|_, _, window, cx| send_one(window, cx)));
    let row = div().flex().flex_wrap().items_center().gap_2().child(send);
    let said = match &shell.startup.tastes.0 {
        None => return row,
        Some(Ok(())) if cfg!(windows) => tr("ui.guide.tastes.sent_windows"),
        Some(Ok(())) => tr("ui.guide.tastes.sent"),
        Some(Err(error)) => trf("ui.guide.tastes.not_sent", &[("detail", error.to_string())]),
    };
    let settings = cfg!(windows).then(|| {
        button(
            "guide-system-notifications",
            tr("ui.guide.tastes.system"),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            if let Err(error) = crate::opener::open_url("ms-settings:notifications") {
                shell.store.error = Some(error.into());
                cx.notify();
            }
        }))
    });
    row.child(muted(said)).children(settings)
}
