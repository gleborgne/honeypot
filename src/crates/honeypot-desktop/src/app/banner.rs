//! The red line under the header: what went wrong, and on demand the technical reason with the log
//! of the service.

use gpui_kit::*;

use crate::app::Shell;
use crate::store::{Problem, Store};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

pub(crate) fn render(store: &Store, cx: &mut Context<Shell>) -> Option<Div> {
    // A lost connection explains the other errors: it is shown alone, until it comes back. When
    // the last state is known, a grey band says it: only a refused action is left to tell.
    let cut = store.outage.is_some();
    let connection = store.connection.as_ref().filter(|_| !cut);
    let lost = connection.is_some();
    let read_error = store.read_error.as_ref().filter(|_| !cut);
    let problem = match (connection, &store.error, read_error) {
        (Some(reason), _, _) => Problem::from(format!("{} {reason}", tr("ui.app.connection_lost"))),
        (None, Some(error), _) => Problem {
            text: sentence(&error.text),
            detail: error.detail.clone(),
        },
        (None, None, Some(error)) => Problem {
            text: format!("{} {}", tr("ui.app.service_error"), error.text),
            detail: error.detail.clone(),
        },
        (None, None, None) => return None,
    };
    let open = store.detail_open.as_ref() == Some(&problem);
    let more = problem.detail.is_some().then(|| {
        let label = if open {
            "ui.app.hide_detail"
        } else {
            "ui.app.show_detail"
        };
        let chevron = if open {
            AppIcon::ChevronDown
        } else {
            AppIcon::ChevronRight
        };
        icon_button("banner-detail", chevron, tr(label), IconBtnKind::Ghost)
            .aria_expanded(open)
            .on_click(unfold(&problem, open, cx))
    });
    let dismiss = (!lost).then(|| {
        icon_button(
            "dismiss-banner",
            AppIcon::Close,
            tr("ui.lifecycle.notice.dismiss"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            cx.stop_propagation();
            this.store.error = None;
            this.store.read_error = None;
            this.store.detail_open = None;
            cx.notify();
        }))
    });
    let line = div()
        .id("banner-line")
        .flex()
        .items_center()
        .gap_2()
        .children(more)
        .child(div().flex_1().min_w_0().child(problem.text.clone()))
        .children(dismiss);
    let line = if problem.detail.is_some() {
        // The whole line is the target of the mouse; the chevron serves the keyboard.
        line.cursor_pointer().on_click(unfold(&problem, open, cx))
    } else {
        line
    };
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_2()
            .px_4()
            .py(px(6.))
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .text_size(theme::text_secondary())
            .child(line)
            .children(problem.detail.filter(|_| open).map(|text| detail(text, cx))),
    )
}

/// The reasons are written to follow a colon: alone, one starts with a capital.
pub(crate) fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(letters).collect()
}

fn unfold(
    problem: &Problem,
    open: bool,
    cx: &mut Context<Shell>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let shown = (!open).then(|| problem.clone());
    cx.listener(move |this, _: &ClickEvent, _, cx| {
        cx.stop_propagation();
        this.store.detail_open = shown.clone();
        cx.notify();
    })
}

/// The words of the service, and its log for what came before.
fn detail(text: String, cx: &mut Context<Shell>) -> Div {
    let log = crate::service_process::data_layout()
        .map(|layout| layout.service_log())
        .filter(|log| log.is_file());
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .pb_1()
        .child(
            div()
                .id("banner-detail-text")
                .w_full()
                .max_h(px(200.))
                .overflow_y_scroll()
                .text_color(c(theme::TEXT))
                .child(mono_block(text)),
        )
        .children(log.map(|log| {
            icon_button(
                "banner-log",
                AppIcon::FileRead,
                tr("ui.service.open_log"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| crate::opener::open_with_system(&log, cx)))
        }))
}
