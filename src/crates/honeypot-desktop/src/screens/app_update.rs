//! The update of HoneyPot on screen: the chip of the header and what it opens, the band of the
//! Board while the agents end their action, the question before cutting them, and how it went.
//! The card of the settings is in `global_settings/update_card.rs`; the words come from
//! `honeypot_view::app_update`, the work from `updates.rs`.

use gpui_kit::*;
use honeypot_core::TaskId;
use jiff::Timestamp;

use crate::app::{NavTarget, Route, Shell};
use crate::screens::pickers;
use crate::screens::thread::{Leave, may_leave};
use crate::task_windows;
use crate::updates::{Updater, page_of};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::app_update::{AppUpdate, Stage, Way};

mod band;

pub use band::board_band;

/// Width of what the chip opens.
const PANEL: f32 = 400.;

pub struct UpdateState {
    /// What the updater said last.
    pub view: AppUpdate,
    seen: u64,
    /// What the chip opens.
    open: bool,
    /// "Cut and update?"
    asks: bool,
    /// The detail of a failed update.
    detail: bool,
}

impl UpdateState {
    pub fn new(cx: &App) -> Self {
        let updater = cx.global::<Updater>();
        Self {
            seen: updater.changes(),
            view: updater.view(),
            open: false,
            asks: false,
            detail: false,
        }
    }

    pub fn close(&mut self) -> bool {
        std::mem::take(&mut self.asks) || std::mem::take(&mut self.open)
    }

    /// The service is stopped on purpose: nobody has to know it does not answer.
    pub fn is_installing(&self) -> bool {
        self.view.stage == Stage::Installing
    }

    /// What the card of this task says of the update.
    pub fn on_card(&self, task: &TaskId) -> Option<(String, Option<String>)> {
        self.view.on_card(task)
    }
}

/// At each pump. `true` when something changed.
pub fn follow(shell: &mut Shell, cx: &App) -> bool {
    let updater = cx.global::<Updater>();
    // What is being written must not go with the window.
    if shell.new_task.is_open() || shell.points.writing() || shell.prepare.dialog_open() {
        updater.wrote();
    }
    let changes = updater.changes();
    if changes == shell.update.seen {
        return false;
    }
    shell.update.seen = changes;
    shell.update.view = updater.view();
    // There is nobody left to cut.
    shell.update.asks &= shell.update.view.stage == Stage::Waiting;
    true
}

/// "Update", wherever it is. A command that runs in a terminal is asked about first.
pub fn begin(shell: &mut Shell, cx: &mut Context<Shell>) {
    shell.update.open = false;
    if may_leave(shell, Leave::Update, cx) {
        // The question of another window, where a command runs, goes on with the update.
        let asks = task_windows::others(shell, cx)
            .into_iter()
            .find(|(_, other)| other.update(cx, |other, cx| !may_leave(other, Leave::Update, cx)));
        match asks {
            Some((handle, _)) => {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
            None => go(shell, cx),
        }
    }
    cx.notify();
}

/// [`begin`], once nothing in a terminal is in the way.
pub fn go(shell: &mut Shell, cx: &mut Context<Shell>) {
    let updater = cx.global::<Updater>().clone();
    updater.begin();
    follow(shell, cx);
    cx.notify();
}

/// Opens a page of GitHub.
pub(super) fn open_page(shell: &mut Shell, page: &str, cx: &mut Context<Shell>) {
    if !crate::quiet::skips_opening(page)
        && let Err(why) = crate::opener::open_url(page)
    {
        shell.store.error = Some(why.into());
    }
    cx.notify();
}

/// The chip of the header, quiet: an update is never urgent. `narrow`: without its words.
pub fn chip(shell: &Shell, narrow: bool, cx: &mut Context<Shell>) -> Option<Div> {
    let view = &shell.update.view;
    let label: SharedString = view.chip(shell.route == Route::Board)?.into();
    let open = shell.update.open;
    let waits = matches!(view.stage, Stage::Waiting | Stage::Installing);
    let chip = div()
        .id("update-chip")
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .h(px(32.))
        .px_3()
        .rounded(theme::radius())
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .bg(c(if open {
            theme::SURFACE_MUTED
        } else {
            theme::SURFACE
        }))
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_expanded(open)
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |this, _, window, cx| {
            if waits {
                this.go_section(NavTarget::Board, window, cx);
                return;
            }
            this.update.open = !this.update.open;
            if this.update.open {
                cx.global::<Updater>().look();
            }
            cx.notify();
        }))
        .child(icon(AppIcon::Update, ICON_SMALL))
        .children((!narrow).then(|| label.clone()));
    let chip = focusable(chip);
    let chip = if narrow {
        with_tooltip(chip, label)
    } else {
        chip
    };
    let panel = open.then(|| pickers::below(panel(shell, cx), true));
    Some(div().relative().flex_none().child(chip).children(panel))
}

/// Under the chip: the version, what is new, and what a click does to the agents.
fn panel(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let view = &shell.update.view;
    let offer = view.offer.clone();
    let version = offer.as_ref().map(|o| o.version.clone());
    let head = div()
        .flex()
        .items_baseline()
        .gap_2()
        .child(
            div()
                .font_family(theme::display())
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(trf(
                    "ui.update.pop.title",
                    &[("version", version.unwrap_or_default())],
                )),
        )
        .child(small(trf(
            "ui.update.pop.have",
            &[("version", view.current.clone())],
        )));
    let news = offer.iter().flat_map(|o| &o.news).map(|line| {
        div()
            .flex()
            .gap_2p5()
            .child(div().flex_none().pt(px(8.)).child(bullet()))
            .child(div().flex_1().min_w_0().child(line.clone()))
    });
    let page = offer.as_ref().map(|o| o.page.clone()).unwrap_or_default();
    let all = button("update-all", tr("ui.update.pop.all"), BtnKind::Ghost)
        .px_0()
        .underline()
        .on_click(cx.listener(move |this, _, _, cx| open_page(this, &page, cx)));
    let (bold, rest) = view.what_happens();
    let agents = div()
        .flex()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .bg(c(theme::SURFACE_MUTED))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon(AppIcon::Agent, ICON)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .children(bold.map(|bold| div().font_weight(FontWeight::SEMIBOLD).child(bold)))
                .child(div().child(rest)),
        );
    let by_command = view.way == Way::ByCommand && view.stage != Stage::Installed;
    let label = match (&view.stage, by_command) {
        (Stage::Installed, _) => tr("ui.update.restart"),
        (_, true) => tr("ui.update.how"),
        _ => tr("ui.update.go"),
    };
    let go = card_button(button("update-go", label, BtnKind::Primary));
    let go = go.on_click(cx.listener(move |this, _, window, cx| {
        if by_command {
            this.update.open = false;
            this.go(Route::GlobalSettings, window, cx);
        } else {
            begin(this, cx);
        }
    }));
    let later = card_button(button(
        "update-later",
        tr("ui.update.later"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|this, _, _, cx| {
        this.update.open = false;
        cx.notify();
    }));
    card()
        .id("update-panel")
        .occlude()
        .w(px(PANEL))
        .p_5()
        .gap_3()
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
        .text_size(theme::text_body())
        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
            this.update.open = false;
            cx.notify();
        }))
        .child(head)
        .child(div().flex().flex_col().gap_1().children(news))
        .child(div().flex().child(all))
        .child(agents)
        .child(div().flex().gap_2().child(go).child(later))
}

fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// The question before cutting the agents, over the window.
pub fn dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.update.asks {
        return None;
    }
    let (title, text) = shell.update.view.cut_question(Timestamp::now());
    let stay = |this: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        this.update.asks = false;
        cx.notify();
    };
    let panel = modal_panel(460.)
        .child(dialog_title(
            title,
            dialog_close("update-cut-x", true).on_click(cx.listener(stay)),
        ))
        .child(div().child(text))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap_2()
                .child(
                    button(
                        "update-cut-wait",
                        tr("ui.update.cut.wait"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(stay)),
                )
                .child(
                    button("update-cut-go", tr("ui.update.cut.go"), BtnKind::Danger).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.update.asks = false;
                            cx.global::<Updater>().cut();
                            cx.notify();
                        }),
                    ),
                ),
        );
    Some(modal("update-cut", panel))
}

/// `--screen update-…` (mock).
pub fn demo(shell: &mut Shell, name: &str) {
    match name {
        "update-popover" => shell.update.open = true,
        "update-cut" => shell.update.asks = true,
        _ => {}
    }
}
