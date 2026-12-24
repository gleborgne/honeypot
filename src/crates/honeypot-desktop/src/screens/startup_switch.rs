//! The switch "start with my session", in the guide and in the machine settings.

use gpui_kit::*;

use crate::app::Shell;
use crate::autostart;
use crate::screens::global_settings::{switch_row, toggle};
use honeypot_ui::i18n::{tr, trf};

const LABEL: &str = "ui.startup.switch";

/// `None` where this build cannot start with the session.
pub(crate) fn startup_switch(cx: &mut Context<Shell>) -> Option<Div> {
    if !autostart::is_offered() {
        return None;
    }
    let on = autostart::is_on();
    let switch = toggle("start-with-session", on, true)
        .role(Role::Switch)
        .aria_label(tr(LABEL))
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .on_click(cx.listener(move |shell, _, _, cx| {
            let failed = autostart::set(!on).err();
            let failed =
                failed.map(|error| trf("ui.startup.failed", &[("detail", error.to_string())]));
            shell.store.error = failed.map(|text| text.to_string().into());
            cx.notify();
        }));
    // A Linux desktop may have no tray: the window opens then.
    let help = if cfg!(target_os = "linux") {
        "ui.startup.help_linux"
    } else {
        "ui.startup.help"
    };
    Some(switch_row(LABEL, help, switch))
}
