//! "Updates": the version of HoneyPot, the next one, and what the person wants of them.

use gpui_kit::*;
use jiff::Timestamp;

use super::controls::{page_card, setting_row, toggle};
use crate::app::Shell;
use crate::prefs;
use crate::screens::app_update::begin;
use crate::updates::Updater;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::app_update::{Stage, Way};

pub(super) fn update_card(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    // The settings of another machine: this app is not what they are about.
    if shell.service.is_attached() {
        return None;
    }
    let view = &shell.update.view;
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(220.))
        .child(div().font_weight(FontWeight::MEDIUM).child(view.status()))
        .child(muted(view.status_help(Timestamp::now())));
    let mut line = div().flex().flex_wrap().items_center().gap_3().child(words);
    let card = page_card("ui.update.settings.title");
    if view.way == Way::Never {
        return Some(card.child(line));
    }
    let busy = view.checking
        || matches!(
            view.stage,
            Stage::Downloading { .. } | Stage::Waiting | Stage::Installing | Stage::Installed
        );
    let check = button_with_icon(
        "update-check",
        AppIcon::Refresh,
        tr("ui.update.settings.check"),
        BtnKind::Secondary,
    );
    line = line.child(if busy {
        disabled(check)
    } else {
        check.on_click(cx.listener(|_, _, _, cx| {
            cx.global::<Updater>().check();
            cx.notify();
        }))
    });
    let command = match &view.stage {
        Stage::Ready { command } => command.clone(),
        _ => None,
    };
    let go = match view.stage {
        Stage::Found | Stage::Ready { .. } if command.is_none() => Some("ui.update.go"),
        Stage::Installed => Some("ui.update.restart"),
        _ => None,
    };
    line = line.children(go.map(|label| {
        button("update-settings-go", tr(label), BtnKind::Primary)
            .on_click(cx.listener(|this, _, _, cx| begin(this, cx)))
    }));
    let auto = toggle(
        "update-auto",
        tr("ui.update.settings.auto"),
        prefs::update_download(),
        true,
    )
    .on_click(cx.listener(|_, _, _, cx| {
        let on = !prefs::update_download();
        prefs::set_update_download(on);
        if on {
            cx.global::<Updater>().check();
        }
        cx.notify();
    }));
    let resume = view.resume;
    let again = toggle(
        "update-resume",
        tr("ui.update.settings.resume"),
        resume,
        true,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.global::<Updater>().set_resume(!resume);
        cx.notify();
    }));
    Some(
        card.child(line)
            .children(command.map(|command| command_block(command, cx)))
            .child(setting_row(
                "ui.update.settings.auto",
                "ui.update.settings.auto_help",
                auto,
            ))
            .child(setting_row(
                "ui.update.settings.resume",
                "ui.update.settings.resume_help",
                again,
            )),
    )
}

/// Linux: only the person can install a package.
fn command_block(command: String, cx: &mut Context<Shell>) -> Div {
    let copied = command.clone();
    let copy = icon_button(
        "update-copy",
        AppIcon::Copy,
        tr("ui.update.settings.copy"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
    }));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(muted(tr("ui.update.settings.command")))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pl_3()
                .pr_1()
                .py_1()
                .rounded(theme::radius_small())
                .border_1()
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE_SOFT))
                .font_family(theme::mono())
                .text_size(theme::text_log())
                .child(selectable("update-command", command).flex_1())
                .child(copy),
        )
}
