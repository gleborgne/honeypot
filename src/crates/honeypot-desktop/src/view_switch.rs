//! Two views of one YAML file: the structured editor and the raw YAML. Shared by every screen
//! that edits a file of the root folder (projects here; agents and orchestrations can reuse it).
//!
//! - [`view_switch`] draws the "Editor / YAML" switch.
//! - [`yaml_editor`] builds the code editor (line numbers, monospace).
//! - [`show_diagnostics`] puts the service's diagnostics on the lines of that editor, and
//!   [`diagnostics_list`] lists them under it, with their line.
//!
//! The screen keeps one draft: going to YAML serializes it, coming back parses the text (and
//! stays on YAML when the text does not parse). One Save, whatever the view.

use gpui_kit::base::input::{Diagnostic, DiagnosticSeverity as EditorSeverity, Position};
use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use crate::client::config::{ConfigDiagnostic, DiagnosticSeverity};
use crate::i18n::{tr, trf};
use crate::icons::{IconName, icon};
use crate::theme::{self, c};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// The structured form.
    #[default]
    Form,
    /// The file as text.
    Yaml,
}

/// The "Editor / YAML" switch. `on_pick` runs when the user picks the other view; the screen
/// decides whether it may switch (a YAML text that does not parse keeps the YAML view).
pub fn view_switch<V: 'static>(
    id: &str,
    current: ViewMode,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, ViewMode, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    let segment = |mode: ViewMode, name: IconName, label: SharedString, cx: &mut Context<V>| {
        let selected = mode == current;
        let on_pick = on_pick.clone();
        let mut seg = div()
            .id(SharedString::from(format!("{id}-{mode:?}")))
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(26.))
            .px(px(10.))
            .rounded(theme::radius_small())
            .text_size(px(theme::TEXT_SECONDARY))
            .font_weight(FontWeight::MEDIUM)
            .child(icon(name).size(px(14.)))
            .child(label);
        if selected {
            seg = seg
                .bg(c(theme::SURFACE))
                .text_color(c(theme::TEXT))
                .shadow_sm();
        } else {
            seg = seg
                .text_color(c(theme::TEXT_SUBTLE))
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    on_pick(this, mode, window, cx)
                }));
        }
        seg
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .p(px(3.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .child(segment(
            ViewMode::Form,
            IconName::Form,
            tr("ui.view_switch.form"),
            cx,
        ))
        .child(segment(
            ViewMode::Yaml,
            IconName::Code,
            tr("ui.view_switch.yaml"),
            cx,
        ))
}

/// A YAML code editor with line numbers.
pub fn yaml_editor<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Entity<EditorState> {
    cx.new(|cx| EditorState::new(window, cx).language("yaml"))
}

/// Marks the lines of `editor` that the diagnostics point at (the others are cleared).
pub fn show_diagnostics<V: 'static>(
    editor: &Entity<EditorState>,
    diagnostics: &[ConfigDiagnostic],
    cx: &mut Context<V>,
) {
    editor.update(cx, |state, cx| {
        let text = state.value().to_string();
        if let Some(set) = state.diagnostics_mut() {
            set.clear();
            for d in diagnostics {
                // The service counts lines and columns from 1.
                let Some(line) = d.line.map(|l| l.saturating_sub(1)) else {
                    continue;
                };
                let width = text
                    .lines()
                    .nth(line as usize)
                    .map_or(1, |l| l.chars().count().max(1) as u32);
                let start = d.column.map_or(0, |col| col.saturating_sub(1)).min(width);
                let end = if start >= width { start + 1 } else { width };
                let severity = match d.severity {
                    DiagnosticSeverity::Error => EditorSeverity::Error,
                    DiagnosticSeverity::Warning => EditorSeverity::Warning,
                };
                set.push(
                    Diagnostic::new(Position::new(line, start)..Position::new(line, end), {
                        d.message.clone()
                    })
                    .with_severity(severity),
                );
            }
        }
        cx.notify();
    });
}

/// The diagnostics in words, each with its line when it has one.
pub fn diagnostics_list(diagnostics: &[ConfigDiagnostic]) -> Div {
    let mut list = div().flex().flex_col().gap_1();
    for d in diagnostics {
        let color = match d.severity {
            DiagnosticSeverity::Error => theme::DANGER,
            DiagnosticSeverity::Warning => theme::TEXT_STRONG_MUTED,
        };
        let mut row = div()
            .flex()
            .items_start()
            .gap_2()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(color))
            .child(
                div()
                    .flex_none()
                    .pt(px(2.))
                    .child(icon(IconName::TriangleAlert).size(px(14.))),
            );
        if let Some(line) = d.line {
            row = row.child(
                div()
                    .flex_none()
                    .font_family(theme::MONO)
                    .text_size(px(theme::TEXT_META))
                    .pt(px(1.))
                    .child(trf("ui.view_switch.line", &[("line", line.to_string())])),
            );
        }
        list = list.child(row.child(div().flex_1().min_w_0().child(d.message.clone())));
    }
    list
}
