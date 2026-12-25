//! The part of the page of the shortcuts about the one that works outside HoneyPot.

use gpui_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::quick_note::{Combo, Held, Refusal, Tone, setting};

use crate::app::Shell;
use crate::global_keys::{self, GlobalKeys};

/// Its name among the shortcuts being recorded.
pub const ID: &str = "quick-note";

/// Keys pressed while the shortcut is being recorded. They stay asked for after a refusal.
pub fn record(shell: &mut Shell, key: &Keystroke, cx: &mut Context<Shell>) {
    let held = Held {
        ctrl: key.modifiers.control,
        meta: key.modifiers.platform,
        alt: key.modifiers.alt,
        shift: key.modifiers.shift,
    };
    let taken = Combo::from_press(held, &key.key).and_then(|combo| {
        if let Some(action) = shell.shortcuts.used_by(&combo.name()) {
            return Err(Refusal::InApp(honeypot_ui::i18n::tr(action).into()));
        }
        global_keys::change(combo, cx)
    });
    match taken {
        Ok(()) => shell.shortcuts.cancel(),
        Err(refused) => shell.shortcuts.refused = Some(refused),
    }
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let keys = cx.try_global::<GlobalKeys>()?;
    let recording = shell.shortcuts.capture == Some(ID);
    let words = setting(
        &keys.shortcut,
        recording,
        shell.shortcuts.refused.as_ref(),
        cfg!(target_os = "macos"),
    );
    let kind = if recording {
        BtnKind::Primary
    } else {
        BtnKind::Secondary
    };
    let value = button("key-quick-note", words.value, kind);
    let value = if words.enabled {
        value.on_click(cx.listener(move |this, _, _, cx| {
            this.shortcuts.cancel();
            this.shortcuts.capture = (!recording).then_some(ID);
            cx.notify();
        }))
    } else {
        value.opacity(0.5).cursor_default()
    };
    // Where the other rows have it, so the keys line up.
    let disable = icon_button(
        "disable-quick-note",
        AppIcon::Close,
        words.disable,
        IconBtnKind::Ghost,
    );
    let disable = if words.can_disable {
        disable.on_click(cx.listener(|this, _, _, cx| {
            this.shortcuts.cancel();
            global_keys::disable(cx);
            cx.notify();
        }))
    } else {
        disable.invisible()
    };
    let note = words.note.map(|(tone, text)| {
        let color = match tone {
            Tone::Plain => theme::TEXT_SUBTLE,
            Tone::Warning => theme::ACCENT_TEXT_ON_SOFT,
            Tone::Error => theme::DANGER,
        };
        div()
            .text_size(theme::text_secondary())
            .text_color(c(color))
            .child(text)
    });
    Some(
        div()
            .flex()
            .flex_col()
            .gap_2()
            .mt_2()
            .pt_3()
            .border_t_1()
            .border_color(c(theme::BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(words.title)
                            .child(muted(words.help)),
                    )
                    .child(value)
                    .child(disable),
            )
            .children(note),
    )
}
