//! The shared header: the views of the tasks, the service chip, the buttons.

use gpui_kit::*;

use super::project_mode::main_window;
use super::{NavTarget, Route, Shell};
use crate::identity::IS_DEV;
use crate::screens::{app_update, new_task, onboarding, project_sheet};
use crate::service_process::ServiceState;
use crate::window_bar::{HEADER, bar, still};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// The views of the tasks, in the header: `(element id, label key, icon, section, shortcut)`.
const NAV: [(&str, &str, AppIcon, NavTarget, &str); 3] = [
    (
        "nav-board",
        "ui.nav.board",
        AppIcon::NavBoard,
        NavTarget::Board,
        "1",
    ),
    (
        "nav-thread",
        "ui.nav.thread",
        AppIcon::NavThread,
        NavTarget::Thread,
        "2",
    ),
    (
        "nav-projects",
        "ui.nav.projects",
        AppIcon::NavProjects,
        NavTarget::Projects,
        "3",
    ),
];

/// Under this width of the window, the logo goes without its name.
const NO_NAME: Pixels = px(820.);
/// Under this one, the views are icons only, their names in the tooltips.
const ICONS_ONLY: Pixels = px(740.);
/// Under it, everything comes closer: the buttons on the right must not go under those of the window.
const TIGHT: Pixels = px(660.);
/// Under this one, the chip of the update is its icon only.
const CHIP_WORDS: Pixels = px(1000.);
/// What that icon takes from the rest of the header.
const CHIP: Pixels = px(60.);
/// What the "DEV" tag of a development build takes from it.
const DEV_TAG: Pixels = px(56.);

impl Shell {
    /// The "Board / Thread / Projects" switch.
    fn nav(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let icons_only = width < ICONS_ONLY;
        let mut nav = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_0p5()
            .p(px(3.))
            .rounded(theme::radius())
            .bg(c(theme::SURFACE_MUTED));
        for (id, key, name, target, shortcut) in NAV {
            if self.within.is_some() && target == NavTarget::Projects {
                continue;
            }
            let label = tr(key);
            let mut item = div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .h(px(34.))
                .px(if width < TIGHT { px(6.) } else { px(14.) })
                .rounded(theme::radius_small())
                .border_1()
                .text_size(theme::text_body())
                .whitespace_nowrap()
                .cursor_pointer()
                .role(Role::Tab)
                .aria_label(label.clone())
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_section(target, window, cx)),
                )
                .child(icon(name, ICON))
                .children((!icons_only).then(|| label.clone()));
            item = if NavTarget::of(&self.route) == target {
                item.bg(c(theme::SURFACE))
                    .border_color(c(theme::BORDER_STRONG))
                    .font_weight(FontWeight::SEMIBOLD)
            } else {
                item.border_color(gpui_kit::transparent_black())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .hover(|s| s.text_color(c(theme::TEXT)))
            };
            nav = nav.child(with_tooltip_lines(
                focusable(item),
                self.shortcuts.tip(shortcut, label),
            ));
        }
        nav
    }

    /// The service chip, only when the service has a problem (DESIGN.md "Navigation"): its state
    /// in words, the details in the tooltip. A service that works says nothing.
    pub(super) fn service_chip(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        // The grey band says it, with the hour of what is shown.
        if self.store.outage.is_some() || self.update.is_installing() {
            return None;
        }
        let (color, label, long): (theme::Color, SharedString, SharedString) =
            match self.service.state() {
                ServiceState::Running { .. } if self.store.connection.is_none() => return None,
                ServiceState::Running { .. } => (
                    theme::DANGER,
                    tr("ui.header.service_unreachable"),
                    tr("ui.app.connection_lost"),
                ),
                ServiceState::Connecting => (
                    theme::RUNNING,
                    onboarding::connecting_text(self),
                    onboarding::connecting_text(self),
                ),
                ServiceState::NeedsRoot => (
                    theme::ACCENT,
                    tr("ui.service.needs_root"),
                    tr("ui.service.needs_root"),
                ),
                ServiceState::Failed(_) => (
                    theme::DANGER,
                    onboarding::failed_text(self),
                    onboarding::failed_text(self),
                ),
            };
        let mut lines = vec![long];
        if let Some(url) = self.service.url() {
            lines.push(trf("ui.header.service_url", &[("url", url)]));
        }
        if let Some(view) = &self.global.view {
            lines.push(trf(
                "ui.header.service_root",
                &[("path", view.active_root.display().to_string())],
            ));
        }
        lines.push(trf(
            "ui.header.app_version",
            &[("version", env!("CARGO_PKG_VERSION").to_string())],
        ));
        lines.push(tr("ui.header.service_open"));
        let chip = div()
            .id("service-chip")
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .h(px(28.))
            .px_2()
            .rounded(theme::radius_small())
            .whitespace_nowrap()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::GlobalSettings, window, cx)))
            .child(status_dot(Some(color)))
            .child(label);
        Some(with_tooltip_lines(focusable(chip), lines))
    }

    pub(super) fn header(&mut self, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        // The window of a project leaves the rest of the app to the main one.
        let within = self.within.clone();
        let update = match within {
            Some(_) => None,
            None => app_update::chip(self, width < CHIP_WORDS, cx),
        };
        let width = if update.is_some() {
            width - CHIP
        } else {
            width
        };
        // In a narrow window, the blue logo alone says it.
        let dev_tag = IS_DEV && width >= TIGHT + DEV_TAG;
        let width = if dev_tag { width - DEV_TAG } else { width };
        let in_chats = self.route == Route::Chats;
        let mut chats = square_button(
            "nav-chats",
            AppIcon::Chat,
            vec![tr("ui.nav.chats")],
            SquareKind::Ghost,
        )
        .on_click(cx.listener(|this, _, window, cx| this.go(Route::Chats, window, cx)));
        if in_chats {
            chats = chats.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT));
        }
        let in_config = NavTarget::of(&self.route) == NavTarget::Config;
        let mut settings = square_button(
            "nav-config",
            AppIcon::Settings,
            self.shortcuts.tip("4", tr("ui.nav.config")),
            SquareKind::Ghost,
        )
        .on_click(
            cx.listener(|this, _, window, cx| this.go_section(NavTarget::Config, window, cx)),
        );
        if in_config {
            settings = settings
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT));
        }
        let add = square_button(
            "new-task",
            AppIcon::Plus,
            self.shortcuts.tip("new", tr("ui.header.new_task")),
            SquareKind::Primary,
        )
        // The click leaves the keyboard where it is: the dialog gives it back there.
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(cx.listener(|this, _, window, cx| new_task::open(this, window, cx)));
        let sheet = (within.as_ref())
            .map(|project| project_sheet::sheet_button(self, project, "header", cx));
        let actions = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(if width < TIGHT { px(4.) } else { px(12.) })
            .children(self.service_chip(cx))
            .children(update)
            .child(
                square_button(
                    "search",
                    AppIcon::Search,
                    self.shortcuts.tip("palette", tr("ui.palette.open")),
                    SquareKind::Ghost,
                )
                // The palette gives the keyboard back to where it was.
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(|this, _, window, cx| {
                    crate::screens::command_palette::open(this, window, cx)
                })),
            )
            .children(within.is_none().then_some(chats))
            .children(sheet)
            .child(
                square_button(
                    "add-point",
                    AppIcon::AddPoint,
                    self.shortcuts.tip("point", tr("ui.points.add")),
                    SquareKind::Ghost,
                )
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(cx.listener(|this, _, window, cx| {
                    crate::screens::points::note_here(this, window, cx)
                })),
            )
            .child(add)
            .child(match within {
                Some(_) => main_window(cx),
                None => settings,
            });
        let content = div()
            .flex()
            .items_center()
            .gap_3()
            .pl(px(20.))
            .pr_2()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2p5()
                    .mr(if width < TIGHT { px(0.) } else { px(12.) })
                    .child(img(honeypot_ui::logo::header_logo()).size(px(26.)))
                    .children(within.is_some().then(|| {
                        div()
                            .max_w(px(if width < NO_NAME { 120. } else { 280. }))
                            .truncate()
                            .text_size(theme::text_heading())
                            .font_weight(FontWeight::BOLD)
                            .child(self.titled.clone())
                    }))
                    .children((within.is_none() && width >= NO_NAME).then(|| {
                        div()
                            .text_size(theme::text_heading())
                            .font_weight(FontWeight::BOLD)
                            .child("HoneyPot")
                    }))
                    .children(dev_tag.then(onboarding::dev_tag).flatten()),
            )
            .child(still(self.nav(width, cx)))
            .child(div().flex_1())
            .child(still(actions));
        div()
            .flex_none()
            .bg(c(theme::SURFACE))
            .border_b_1()
            .border_color(c(theme::BORDER))
            .child(bar(HEADER, content))
    }
}
