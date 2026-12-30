//! The problems of a draft: in the YAML editor and as a list.

use gpui_kit::component::input::EditorState;
use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::config::{ConfigDiagnostic, DiagnosticSeverity};
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::show_diagnostics;
use honeypot_view::catalog_draft::LocalProblem;

// ---------------------------------------------------------------- the editor's parts

/// A problem of the draft, from the service or from the app's own parser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    /// 1-based.
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub warning: bool,
}

impl Problem {
    pub fn local(p: &LocalProblem) -> Self {
        Self {
            message: p.message.clone(),
            line: p.line,
            column: p.column,
            warning: false,
        }
    }

    pub fn from_service(d: &ConfigDiagnostic) -> Self {
        Self {
            message: d.text(),
            line: d.line,
            column: d.column,
            warning: d.severity == DiagnosticSeverity::Warning,
        }
    }
}

/// Puts the problems on the lines of the YAML editor (the shared [`show_diagnostics`]).
pub fn show_squiggles(editor: &Entity<EditorState>, problems: &[Problem], cx: &mut Context<Shell>) {
    let diagnostics: Vec<ConfigDiagnostic> = problems
        .iter()
        .map(|p| ConfigDiagnostic {
            severity: if p.warning {
                DiagnosticSeverity::Warning
            } else {
                DiagnosticSeverity::Error
            },
            key: String::new(),
            args: Default::default(),
            message: p.message.clone(),
            path: Default::default(),
            line: p.line,
            column: p.column,
        })
        .collect();
    show_diagnostics(editor, &diagnostics, cx);
}

/// The list of problems. A problem with a line moves the YAML editor's cursor there.
pub fn problem_list(
    id: &'static str,
    problems: &[Problem],
    on_line: impl Fn(&mut Shell, u32, u32, &mut Window, &mut Context<Shell>) + Clone + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let mut list = div().flex().flex_col().gap_1();
    for (ix, p) in problems.iter().enumerate() {
        let color = if p.warning {
            theme::ACCENT_TEXT_ON_SOFT
        } else {
            theme::DANGER
        };
        let mut row = div()
            .id(SharedString::from(format!("{id}-{ix}")))
            .flex()
            .items_start()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .child(div().pt(px(2.)).child(icon_colored(
                if p.warning {
                    AppIcon::Failure
                } else {
                    AppIcon::CircleAlert
                },
                ICON_SMALL,
                color,
            )));
        if let Some(line) = p.line {
            let column = p.column.unwrap_or(1);
            let on_line = on_line.clone();
            row = focusable(row)
                .role(Role::Button)
                .aria_label(p.message.clone())
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .on_click(
                    cx.listener(move |this, _, window, cx| on_line(this, line, column, window, cx)),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::mono())
                        .text_color(c(theme::LINK))
                        .child(trf(
                            "ui.catalog.problem.line",
                            &[("line", line.to_string())],
                        )),
                );
        }
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(c(theme::TEXT))
                .child(p.message.clone()),
        );
        list = list.child(row);
    }
    list
}
