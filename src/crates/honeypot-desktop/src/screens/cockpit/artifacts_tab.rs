//! The artifacts tab.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::markdown::markdown_file;
use honeypot_ui::theme::{self, c};
use honeypot_view::markdown_file::is_page;
use honeypot_view::viewmodel::{self};

pub(super) fn artifacts_tab(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let selected = shell
        .cockpit
        .artifact
        .as_ref()
        .map(|(name, _)| name.clone());
    let mut list = div()
        .flex()
        .flex_col()
        .gap_1()
        .w(px(240.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER));
    if exec.artifacts.is_empty() {
        list = list.child(muted(tr("ui.artifact.none")));
    }
    for artifact in &exec.artifacts {
        let name = artifact.name.clone();
        let exec_id = exec.id.clone();
        let is_selected = selected.as_deref() == Some(artifact.name.as_str());
        let mut row = div()
            .id(format!("artifact-{}", artifact.name))
            .role(Role::Button)
            .aria_label(artifact.name.clone())
            .flex()
            .flex_col()
            .px_2()
            .py(px(6.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| {
                let (exec, wanted) = (exec_id.clone(), name.clone());
                let shown = name.clone();
                this.call_to(
                    this.open_machine(),
                    window,
                    cx,
                    move |client| client.artifact(&exec, &wanted),
                    move |this, text, _, _| this.cockpit.artifact = Some((shown, text)),
                );
            }))
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .font_weight(FontWeight::MEDIUM)
                    .child(artifact.name.clone()),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(trf(
                        "ui.artifact.produced_by",
                        &[(
                            "who",
                            viewmodel::producer_label(&artifact.produced_by).to_string(),
                        )],
                    )),
            );
        if is_selected {
            row = row.bg(c(theme::SURFACE_MUTED));
        }
        list = list.child(row);
    }
    let body = match &shell.cockpit.artifact {
        Some((name, text)) if is_page(name, text) => div()
            .px_6()
            .py_4()
            .max_w(px(808.))
            .child(
                markdown_file(SharedString::from(format!("artifact-{name}")), text.clone())
                    .selectable(true)
                    .text_size(theme::text_lead()),
            )
            .into_any_element(),
        Some((_, text)) => div()
            .p_4()
            .child(mono_block(text.clone()))
            .into_any_element(),
        None => empty_state(tr("ui.artifact.pick")).into_any_element(),
    };
    div()
        .flex_auto()
        .flex()
        .child(list)
        .child(div().flex_1().min_w_0().flex().flex_col().child(body))
}
