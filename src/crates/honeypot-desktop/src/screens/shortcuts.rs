//! Configurable shell and quick capture commands. Local editor bindings stay with their views.
use super::{board, command_palette, onboarding, points};
use crate::{
    app::{NavTarget, Shell},
    dictation, prefs,
};
use gpui_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layers;
use honeypot_ui::theme;
use honeypot_view::quick_note::Refusal;
use std::collections::BTreeMap;

mod global;

/// Narrow on purpose: the eye goes from the name of a shortcut to its keys.
const PAGE_WIDTH: f32 = 720.;

#[cfg(target_os = "macos")]
const PRIMARY: &str = "Cmd";
#[cfg(not(target_os = "macos"))]
const PRIMARY: &str = "Ctrl";

fn commands() -> [(&'static str, &'static str, String); 8] {
    [
        ("palette", "ui.palette.open", format!("{PRIMARY}+K")),
        ("point", "ui.points.add", "Alt+N".into()),
        ("dictate", "ui.dictation.start", "Alt+D".into()),
        ("new", "ui.header.new_task", format!("{PRIMARY}+N")),
        ("1", "ui.nav.board", format!("{PRIMARY}+1")),
        ("2", "ui.nav.thread", format!("{PRIMARY}+2")),
        ("3", "ui.nav.projects", format!("{PRIMARY}+3")),
        ("4", "ui.nav.config", format!("{PRIMARY}+4")),
    ]
}
fn chord(k: &Keystroke) -> String {
    let m = k.modifiers;
    let mut words = vec![];
    if m.control {
        words.push("Ctrl");
    }
    if m.platform {
        words.push("Cmd");
    }
    if m.alt {
        words.push("Alt");
    }
    if m.shift {
        words.push("Shift");
    }
    let key = if k.key == "enter" {
        "Enter".to_owned()
    } else {
        k.key.to_uppercase()
    };
    words.push(&key);
    words.join("+")
}

/// The key of a command, for what is drawn without the shell at hand.
pub fn saved_label(id: &str) -> Option<SharedString> {
    let default = || commands().into_iter().find(|c| c.0 == id).map(|c| c.2);
    let key = prefs::shortcuts().remove(id).or_else(default)?;
    (!key.is_empty()).then(|| key.into())
}

#[derive(Default)]
pub struct Shortcuts {
    bindings: BTreeMap<String, String>,
    capture: Option<&'static str>,
    error: Option<&'static str>,
    /// Why the last keys do not open the note window from outside.
    refused: Option<Refusal>,
}
impl Shortcuts {
    pub fn new(window: &Window, cx: &mut Context<Shell>) -> Self {
        let weak = cx.weak_entity();
        let id = window.window_handle().window_id();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() != id || event.keystroke.is_modifier_key() {
                return;
            }
            let _ = weak.update(cx, |this, cx| handle(this, &event.keystroke, window, cx));
        })
        .detach();
        Self {
            bindings: prefs::shortcuts(),
            ..Default::default()
        }
    }
    fn binding(&self, id: &str) -> String {
        self.bindings
            .get(id)
            .cloned()
            .unwrap_or_else(|| commands().into_iter().find(|c| c.0 == id).unwrap().2)
    }
    pub fn label(&self, id: &str) -> Option<SharedString> {
        let s = self.binding(id);
        (!s.is_empty()).then(|| s.into())
    }
    pub fn tip(&self, id: &str, name: SharedString) -> Vec<SharedString> {
        std::iter::once(name).chain(self.label(id)).collect()
    }
    pub fn cancel(&mut self) {
        self.capture = None;
        self.error = None;
        self.refused = None;
    }
    /// The shortcut of the app that has these keys: the name of what it does.
    fn used_by(&self, value: &str) -> Option<&'static str> {
        commands()
            .into_iter()
            .find(|(id, _, _)| self.binding(id) == value)
            .map(|(_, name, _)| name)
    }
    /// They were changed in the settings: every window has the new ones.
    fn say_changed(cx: &mut App) {
        cx.defer(|cx| {
            for (_, shell) in crate::task_windows::all(cx) {
                shell.update(cx, |shell, _| shell.shortcuts.bindings = prefs::shortcuts());
            }
        });
    }
    fn change(&mut self, id: &str, value: String) {
        self.bindings.insert(id.into(), value);
        prefs::set_shortcuts(self.bindings.clone());
        self.cancel();
    }
    fn in_use(&self, id: &str, value: &str) -> bool {
        commands()
            .iter()
            .any(|(other, _, _)| *other != id && self.binding(other) == value)
    }
    fn record(&mut self, id: &str, key: &Keystroke) {
        let m = key.modifiers;
        let value = chord(key);
        let valid = key.key == "enter"
            || (key.key.len() == 1 && key.key.as_bytes()[0].is_ascii_alphanumeric());
        if !valid
            || !(m.control || m.alt || m.platform)
            || m.control && m.alt
            || matches!(
                value.as_str(),
                "Ctrl+C"
                    | "Ctrl+V"
                    | "Ctrl+X"
                    | "Ctrl+Z"
                    | "Ctrl+A"
                    | "Ctrl+F"
                    | "Ctrl+S"
                    | "Ctrl+Y"
                    | "Cmd+C"
                    | "Cmd+V"
                    | "Cmd+X"
                    | "Cmd+Z"
                    | "Cmd+A"
                    | "Cmd+F"
                    | "Cmd+S"
            )
        {
            self.error = Some("ui.keys.invalid");
            return;
        }
        if self.in_use(id, &value) {
            self.error = Some("ui.keys.conflict");
            return;
        }
        self.change(id, value);
    }
}

fn handle(this: &mut Shell, key: &Keystroke, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(id) = this.shortcuts.capture {
        if key.key == "escape" {
            this.shortcuts.cancel()
        } else if id == global::ID {
            global::record(this, key, cx)
        } else if crate::global_keys::name(cx).is_some_and(|taken| taken == chord(key)) {
            this.shortcuts.error = Some("ui.keys.conflict")
        } else {
            this.shortcuts.record(id, key);
            Shortcuts::say_changed(cx);
        }
    } else if key.key == "escape" && !key.modifiers.modified() && dictation::escape(this) {
        // Only the microphone closes: the dialog around the field stays.
    } else if chord(key) == this.shortcuts.binding("dictate") {
        // In every field, those of the dialogs too. A terminal keeps its own keys.
        // The first-launch guide has no model yet, and no room for the sign.
        if onboarding::shows_guide(this) || !dictation::toggle_focused(this, window, cx) {
            return;
        }
    } else if this.palette.open && this.lightbox.is_none() {
        match key.key.as_str() {
            "escape" => command_palette::close(this, cx),
            // Tab stays in the list: the screen under the palette must not take the keyboard.
            "up" | "down" | "tab" => {
                let up = key.key == "up" || key.key == "tab" && key.modifiers.shift;
                command_palette::step(this, up, cx)
            }
            _ if chord(key) == this.shortcuts.binding("palette") => {
                command_palette::close(this, cx)
            }
            // Letters go to the field; the other shortcuts wait for the palette to close.
            _ => return,
        }
    } else if key.key == "escape"
        && this.filter.is_on()
        && this.filter.has_keyboard(window, cx)
        && !crate::focus::overlay_open(this, window, cx)
    {
        this.filter.write("", window, cx);
    } else if key.key == "escape" && points::escape(this, window, cx) {
        // The note, or what was written in the row of a point.
    } else if points::picking(this) && matches!(key.key.as_str(), "up" | "down") {
        points::step(this, key.key == "up", cx);
    } else if matches!(key.key.as_str(), "up" | "down")
        && !key.modifiers.modified()
        && board::list::takes_arrows(this, window, cx)
    {
        board::list::step(this, key.key == "up", window, cx);
    } else {
        let m = key.modifiers;
        if !(m.control || m.platform || m.alt) || m.control && m.alt {
            return;
        }
        let value = chord(key);
        let Some((id, _, _)) = commands()
            .into_iter()
            .find(|(id, _, _)| this.shortcuts.binding(id) == value)
        else {
            return;
        };
        if this.points.noting() {
            return;
        } else {
            match id {
                // A terminal keeps its own keys: Ctrl+K erases to the end of the line there.
                "palette"
                    if !m.platform && super::thread::terminal_has_keyboard(this, window, cx) =>
                {
                    return;
                }
                "palette" => command_palette::open(this, window, cx),
                "point"
                    if !crate::focus::overlay_open(this, window, cx)
                        && matches!(
                            this.service.state(),
                            crate::service_process::ServiceState::Running { .. }
                        ) =>
                {
                    points::note_here(this, window, cx)
                }
                // The page behind a dialog does not move. The new task is put away with its words.
                "new" | "1" | "2" | "3" | "4"
                    if layers::is_open(window, cx)
                        && !layers::is_top(super::new_task::LAYER, window, cx) =>
                {
                    return;
                }
                "new" => super::new_task::open(this, window, cx),
                "1" => this.go_nav(NavTarget::Board, window, cx),
                "2" => this.go_nav(NavTarget::Thread, window, cx),
                "3" => this.go_nav(NavTarget::Projects, window, cx),
                "4" => this.go_nav(NavTarget::Config, window, cx),
                _ => return,
            }
        }
    }
    cx.stop_propagation();
    window.prevent_default();
    cx.notify()
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.shortcuts;
    let mut inside = group(tr("ui.keys.inside"), tr("ui.keys.inside_help"));
    for (id, key, _) in commands() {
        let active = st.capture == Some(id);
        let name = if active {
            tr("ui.keys.press")
        } else {
            st.label(id).unwrap_or_else(|| tr("ui.keys.off"))
        };
        let row = div()
            .flex()
            .items_center()
            .gap_3()
            .child(div().flex_1().child(tr(key)))
            .child(
                button(
                    format!("key-{id}"),
                    name,
                    if active {
                        BtnKind::Primary
                    } else {
                        BtnKind::Secondary
                    },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shortcuts.cancel();
                    this.shortcuts.capture = (!active).then_some(id);
                    cx.notify()
                })),
            )
            .child(
                icon_button(
                    format!("disable-{id}"),
                    AppIcon::Close,
                    tr("ui.keys.disable"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shortcuts.change(id, String::new());
                    Shortcuts::say_changed(cx);
                    cx.notify()
                })),
            );
        inside = inside.child(row);
        if active && let Some(key) = st.error {
            inside = inside.child(super::catalog_kit::field_error(tr(key).to_string()));
        }
    }
    let inside = inside.child(div().flex().pt_1().child(
        button("keys-reset", tr("ui.keys.reset"), BtnKind::Secondary).on_click(cx.listener(
            |this, _, _, cx| {
                this.shortcuts = Shortcuts::default();
                prefs::set_shortcuts(BTreeMap::new());
                Shortcuts::say_changed(cx);
                cx.notify()
            },
        )),
    ));
    let page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(PAGE_WIDTH))
        .p_6()
        .child(page_title(tr("ui.keys.title")))
        .child(muted(tr("ui.keys.help")))
        .child(inside)
        .children(global::render(shell, cx));
    div()
        .id("shortcuts")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

/// The shortcuts that work in the same place: where, then one line each.
fn group(title: SharedString, help: SharedString) -> Div {
    card().p_4().gap_3().child(
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .font_family(theme::display())
                    .text_size(theme::text_title())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(muted(help)),
    )
}

/// The keys of the whole computer were pressed while they are being recorded: they are the ones
/// already saved, and nothing changes. `false` when nothing is being recorded.
pub fn pressed_outside(shell: &mut Shell, cx: &mut Context<Shell>) -> bool {
    let recording = shell.shortcuts.capture == Some(global::ID);
    if recording {
        shell.shortcuts.cancel();
        cx.notify();
    }
    recording
}

/// `--screen keys-…`: the page with the shortcut of the whole computer in a state.
pub fn demo(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    crate::global_keys::demo(name, cx);
    shell.shortcuts.cancel();
    if matches!(name, "keys-recording" | "keys-refused" | "keys-taken") {
        shell.shortcuts.capture = Some(global::ID);
    }
    let keys = || "Ctrl+Alt+U".to_owned();
    shell.shortcuts.refused = match name {
        "keys-refused" => Some(Refusal::AltN),
        "keys-taken" => Some(Refusal::Taken {
            keys: keys(),
            kept: Some("Ctrl+Alt+K".into()),
        }),
        _ => None,
    };
    cx.notify();
}

#[cfg(test)]
mod tests {
    use super::{PRIMARY, Shortcuts, chord};
    use gpui_kit::Keystroke;
    #[test]
    fn the_palette_has_a_key_of_its_own_that_can_change() {
        let mut keys = Shortcuts::default();
        let shortcut = format!("{PRIMARY}+K");
        assert_eq!(keys.binding("palette"), shortcut);
        assert!(keys.in_use("new", &shortcut));
        assert!(!keys.in_use("palette", &shortcut));
        keys.bindings.insert("palette".into(), "Alt+K".into());
        assert_eq!(keys.binding("palette"), "Alt+K");
        assert!(!keys.in_use("new", &shortcut));
    }
    #[test]
    fn conflicts_include_defaults_but_disabled_actions_release_the_key() {
        let mut keys = Shortcuts::default();
        let shortcut = chord(&Keystroke::parse("alt-n").unwrap());
        assert_eq!(keys.binding("point"), shortcut);
        assert!(keys.in_use("new", &shortcut));
        keys.bindings.insert("point".into(), String::new());
        assert!(keys.label("point").is_none());
        assert!(!keys.in_use("new", &shortcut));
        keys.bindings.insert("point".into(), "Alt+P".into());
        assert_eq!(keys.binding("point"), "Alt+P");
        keys.record("point", &Keystroke::parse("ctrl-v").unwrap());
        assert_eq!(keys.error, Some("ui.keys.invalid"));
        assert_eq!(keys.binding("point"), "Alt+P");
    }
}
