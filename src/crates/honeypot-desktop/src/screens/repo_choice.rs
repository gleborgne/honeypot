//! The repositories a run works in: boxes to tick, and how many are.

use std::collections::HashSet;

use gpui_kit::*;

use crate::app::Shell;
use honeypot_ui::checkbox::checkbox;
use honeypot_ui::components::*;
use honeypot_ui::i18n::trf;
use honeypot_ui::theme;

/// Where a form keeps the repositories left out; `None` when it is closed.
type Without = fn(&mut Shell) -> Option<&mut HashSet<String>>;

/// `id`: the start of the names of the boxes, one per form.
pub fn choices(
    id: &str,
    all: &[String],
    without: &HashSet<String>,
    kept_by: Without,
    cx: &mut Context<Shell>,
) -> Div {
    let kept = all.iter().filter(|r| !without.contains(*r)).count();
    let mut row = div().flex().flex_wrap().items_center().gap_x_3().gap_y_1();
    for repo in all {
        let on = !without.contains(repo);
        let name = repo.clone();
        let tick = checkbox(SharedString::from(format!("{id}-{repo}")), name.clone(), on)
            .font_family(theme::mono())
            .text_size(theme::text_secondary());
        row = row.child(tick.on_click(cx.listener(move |shell, _, _, cx| {
            if let Some(without) = kept_by(shell) {
                // The last one stays: a run works somewhere.
                if !without.remove(&name) && kept > 1 {
                    without.insert(name.clone());
                }
            }
            cx.notify();
        })));
    }
    row.child(muted(trf(
        "ui.launch_checks.repos_kept",
        &[("n", kept.to_string()), ("total", all.len().to_string())],
    )))
}
