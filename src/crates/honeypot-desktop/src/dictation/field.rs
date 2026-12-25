//! Writes the spoken words in a field of the app, whatever its kind.

use std::ops::Range;

use gpui_kit::component::input::AnyInputState;
use gpui_kit::*;
use honeypot_dictation::Edit;

/// The same code on each kind of field: they have the same methods and no common trait.
macro_rules! on_text {
    ($field:expr, $otp:expr, |$state:ident| $body:expr) => {
        match $field {
            AnyInputState::Input($state) => $body,
            AnyInputState::Textarea($state) => $body,
            AnyInputState::Editor($state) => $body,
            AnyInputState::Otp(_) => $otp,
        }
    };
}

/// Whether the person can write words there. Never in a secret, which would show in the sound.
pub fn accepts(field: &AnyInputState, cx: &App) -> bool {
    on_text!(field, false, |state| {
        let shown = state.read(cx).presentation();
        shown.is_editable() && !shown.is_masked()
    })
}

/// Makes the change that `change` gives for the text of the field and its selection.
pub fn write(
    field: &AnyInputState,
    change: impl FnOnce(&str, Range<usize>) -> Option<Edit>,
    window: &mut Window,
    cx: &mut App,
) {
    on_text!(field, (), |state| state.update(cx, |state, cx| {
        if let Some(edit) = change(&state.value(), state.selected_range()) {
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.select, cx);
        }
    }))
}
