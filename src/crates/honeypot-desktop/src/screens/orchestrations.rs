//! Orchestrations: read-only list and detail (steps and the YAML file).

use gpui_kit::*;

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trn};
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel::{self, TagKind};

#[derive(Default)]
pub struct OrchState {
    list: Vec<OrchestrationSummary>,
    selected: usize,
    /// The YAML of the selected orchestration was just copied (the copy icon shows a tick).
    copied: bool,
}

/// Kind marker of an orchestration step: `(icon, background, foreground)` tokens.
fn step_marker(kind: StepKind) -> (AppIcon, u32, u32) {
    match kind {
        StepKind::Agent => (AppIcon::Agent, theme::RUNNING_BG, theme::RUNNING_TEXT),
        StepKind::Supervised => (AppIcon::Supervised, theme::RUNNING_BG, theme::RUNNING_TEXT),
        StepKind::HumanGate => (AppIcon::HumanGate, theme::ACCENT, theme::TEXT),
        StepKind::Action => (
            AppIcon::Action,
            theme::SURFACE_MUTED,
            theme::TEXT_STRONG_MUTED,
        ),
        StepKind::Loop => (AppIcon::Loop, theme::SURFACE_MUTED, theme::LINK),
    }
}

impl OrchState {
    pub fn load(&mut self, store: &mut Store) {
        let result = store.client.orchestrations();
        self.list = store.keep(result).unwrap_or_default();
        self.selected = self.selected.min(self.list.len().saturating_sub(1));
    }
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.orchestrations;
    let mut list = div()
        .id("orch-list")
        .flex()
        .flex_col()
        .gap_1()
        .w(px(290.))
        .flex_none()
        .p_3()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    list = list.child(
        div()
            .px_2()
            .pb_1()
            .child(section_label(trn("ui.orch.count", st.list.len()))),
    );
    for (ix, orch) in st.list.iter().enumerate() {
        let mut row = div()
            .id(format!("orch-{ix}"))
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .py(px(7.))
            .rounded(theme::radius_small())
            .cursor_pointer()
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.orchestrations.selected = ix;
                this.orchestrations.copied = false;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(FontWeight::MEDIUM).child(orch.id.clone()))
                    .child(tag(tr(viewmodel::scope_key(orch.scope)), TagKind::Info))
                    .child(if orch.valid {
                        div()
                    } else {
                        tag(tr("ui.orch.invalid"), TagKind::Bad)
                    }),
            )
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(orch.description.clone()),
            );
        if ix == st.selected {
            row = row
                .bg(c(theme::SURFACE))
                .border_1()
                .border_color(c(theme::BORDER));
        }
        list = list.child(row);
    }

    let detail = match st.list.get(st.selected) {
        None => empty_state_icon(AppIcon::Workflow, tr("ui.orch.empty")).into_any_element(),
        Some(orch) => {
            let yaml = orch.yaml.clone();
            let copy_yaml = if st.copied {
                icon_button(
                    "orch-copy-yaml",
                    AppIcon::Check,
                    tr("ui.icons.copied"),
                    IconBtnKind::Ghost,
                )
                .text_color(c(theme::SUCCESS))
            } else {
                icon_button(
                    "orch-copy-yaml",
                    AppIcon::Copy,
                    tr("ui.icons.copy_yaml"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(yaml.clone()));
                    this.orchestrations.copied = true;
                    cx.notify();
                }))
            };
            let mut steps = div().flex().flex_col().gap_2();
            for step in &orch.steps {
                let (marker, bg, fg) = step_marker(step.kind);
                steps = steps.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icon_badge(marker, bg, fg))
                        .child(div().font_weight(FontWeight::MEDIUM).child(step.id.clone()))
                        .child(muted(format!(
                            "{} · {}",
                            tr(viewmodel::step_kind_key(step.kind)),
                            step.detail
                        ))),
                );
            }
            div()
                .id("orch-detail")
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .overflow_y_scroll()
                .child(page_title(orch.id.clone()))
                .child(muted(format!("{} · {}", orch.description, orch.file)))
                .child(muted(tr("ui.orch.read_only")))
                .child(section_label(tr("ui.orch.steps")))
                .child(steps)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(section_label_icon(AppIcon::FileCode, tr("ui.orch.yaml")))
                        .child(copy_yaml),
                )
                .child(mono_block(orch.yaml.clone()))
                .into_any_element()
        }
    };
    div()
        .size_full()
        .flex()
        .child(list)
        .child(detail)
        .into_any_element()
}
