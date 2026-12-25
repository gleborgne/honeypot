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

use crate::components::{AppIcon, ICON, ICON_SMALL, focusable, icon, with_tooltip};
use crate::i18n::{tr, trf};
use crate::theme::{self, c};
use honeypot_client::config::{ConfigDiagnostic, DiagnosticSeverity};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// The structured form.
    #[default]
    Form,
    /// The file as text.
    Yaml,
}

/// The "Editor / YAML" switch.
pub fn view_switch<V: 'static>(
    id: &str,
    current: ViewMode,
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, ViewMode, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    segmented(
        id,
        current,
        &[
            (ViewMode::Form, AppIcon::FormView, tr("ui.view_switch.form")),
            (ViewMode::Yaml, AppIcon::YamlView, tr("ui.view_switch.yaml")),
        ],
        cx,
        on_pick,
    )
}

/// A segmented control: one segment per choice (icon and label), the current one raised.
pub fn segmented<V: 'static, T: Copy + PartialEq + std::fmt::Debug + 'static>(
    id: &str,
    current: T,
    choices: &[(T, AppIcon, SharedString)],
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    let choices: Vec<_> = choices
        .iter()
        .map(|(value, name, label)| (*value, Some(*name), label.clone()))
        .collect();
    segmented_with(id, current, &choices, cx, on_pick)
}

/// The same, with segments that may have no icon.
pub fn segmented_with<V: 'static, T: Copy + PartialEq + std::fmt::Debug + 'static>(
    id: &str,
    current: T,
    choices: &[(T, Option<AppIcon>, SharedString)],
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    // A raised segment alone hardly shows on the dark surfaces.
    let outline = if honeypot_view::theme::active().dark {
        c(theme::BORDER_STRONG)
    } else {
        transparent_black()
    };
    let mut control = div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .p(px(3.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED));
    for (value, name, label) in choices {
        let value = *value;
        let on_pick = on_pick.clone();
        let mut seg = div()
            .id(SharedString::from(format!("{id}-{value:?}")))
            .flex()
            .items_center()
            .gap_1p5()
            .h(px(26.))
            .px(px(9.))
            .border_1()
            .border_color(transparent_black())
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::MEDIUM)
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(value == current)
            .children(name.map(|name| icon(name, ICON_SMALL)))
            .child(label.clone());
        if value == current {
            seg = seg
                .border_color(outline)
                .bg(c(theme::SURFACE))
                .text_color(c(theme::TEXT))
                .shadow(theme::shadow_raised());
        } else {
            seg = focusable(seg)
                .text_color(c(theme::TEXT_SUBTLE))
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(cx.listener(move |this, _, window, cx| on_pick(this, value, window, cx)));
        }
        control = control.child(seg);
    }
    control
}

/// The same with only the icons; the labels are their tooltips.
pub fn segmented_icons<V: 'static, T: Copy + PartialEq + std::fmt::Debug + 'static>(
    id: &str,
    current: T,
    choices: &[(T, AppIcon, SharedString)],
    cx: &mut Context<V>,
    on_pick: impl Fn(&mut V, T, &mut Window, &mut Context<V>) + Clone + 'static,
) -> Div {
    let segments = choices.iter().map(|(value, name, label)| {
        let (value, on_pick) = (*value, on_pick.clone());
        let on = value == current;
        let segment = div()
            .id(SharedString::from(format!("{id}-{value:?}")))
            .flex()
            .items_center()
            .px(px(10.))
            .py(px(5.))
            .rounded(theme::radius_small())
            .border_1()
            .role(Role::Tab)
            .aria_label(label.clone())
            .aria_selected(on)
            .child(icon(*name, ICON));
        let segment = if on {
            segment
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE))
                .text_color(c(theme::TEXT))
        } else {
            focusable(segment)
                .border_color(transparent_black())
                .text_color(c(theme::TEXT_SUBTLE))
                .cursor_pointer()
                .hover(|s| s.text_color(c(theme::TEXT)))
                .on_click(cx.listener(move |this, _, window, cx| on_pick(this, value, window, cx)))
        };
        with_tooltip(segment, label.clone())
    });
    let segments: Vec<_> = segments.collect();
    div()
        .flex()
        .flex_none()
        .items_center()
        .p(px(3.))
        .rounded(theme::radius())
        .bg(c(theme::SURFACE_MUTED))
        .children(segments)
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
                        d.text()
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
            .text_size(theme::text_secondary())
            .text_color(c(color))
            .child(
                div()
                    .flex_none()
                    .pt(px(2.))
                    .child(icon(AppIcon::Failure, ICON_SMALL)),
            );
        if let Some(line) = d.line {
            row = row.child(
                div()
                    .flex_none()
                    .font_family(theme::mono())
                    .text_size(theme::text_meta())
                    .pt(px(1.))
                    .child(trf("ui.view_switch.line", &[("line", line.to_string())])),
            );
        }
        list = list.child(row.child(div().flex_1().min_w_0().child(d.text())));
    }
    list
}
