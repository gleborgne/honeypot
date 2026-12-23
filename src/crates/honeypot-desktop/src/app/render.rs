//! Draws the window: header, banner, the current screen, then menus and dialogs over it.

use gpui_kit::*;

use super::{
    CloseDialog, GoBoard, GoConfig, GoThread, KEY_CONTEXT, NavTarget, NewTask, Route, Shell,
};
use crate::screens::{
    agents, board, chats, close_task, cockpit, concierge, config, delete_task, global_settings,
    launch, lifecycle, new_task, onboarding, orchestrations, remove_project, review, settings,
    sign_in, thread,
};
use crate::service_process::ServiceState;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keyboard shortcuts need focus inside the shell. At start, and when the focused element
        // went away (a closed dialog, a removed row), focus comes back to the shell root.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            .on_action(
                cx.listener(|this, _: &NewTask, window, cx| this.go(Route::NewTask, window, cx)),
            )
            .on_action(cx.listener(|this, _: &GoBoard, window, cx| {
                this.go_nav(NavTarget::Board, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GoThread, window, cx| {
                this.go_nav(NavTarget::Thread, window, cx)
            }))
            .on_action(cx.listener(|this, _: &GoConfig, window, cx| {
                this.go_nav(NavTarget::Config, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseDialog, _, cx| {
                if this.close_top_dialog() {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG))
            .text_color(c(theme::TEXT))
            .font_family(theme::SANS)
            .text_size(px(theme::TEXT_BODY));
        // Until the service runs: its state (first launch, connecting, failed) and nothing else.
        if !matches!(self.service.state(), ServiceState::Running { .. }) {
            let startup = onboarding::render_startup(self, cx);
            return root
                .child(onboarding::minimal_header(self))
                .child(div().flex_1().min_h_0().child(startup));
        }
        let body = if self.startup.ready {
            onboarding::render_ready(self, cx)
        } else {
            match self.route.clone() {
                Route::Board => board::render(self, window, cx),
                Route::Thread => thread::render(self, window, cx),
                Route::Cockpit => cockpit::render(self, window, cx),
                Route::NewTask => new_task::render(self, window, cx),
                Route::Review(_) => review::render(self, window, cx),
                // The Configuration section: its sub-navigation, then the page.
                Route::Orchestrations => {
                    let page = orchestrations::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Agents => {
                    let page = agents::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Settings => {
                    let page = settings::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::GlobalSettings => {
                    let page = global_settings::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Concierge => {
                    let page = concierge::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
                Route::Chats => {
                    let page = chats::render(self, window, cx);
                    config::render(self, page, window, cx)
                }
            }
        };
        root = root.child(self.header(cx));
        // A lost connection explains the other errors: it is shown alone.
        let store = &self.store;
        let refused = store.connection.is_none() && store.error.is_some();
        let banner = match (&store.connection, &store.error, &store.read_error) {
            (Some(reason), _, _) => Some(format!("{} {reason}", tr("ui.app.connection_lost"))),
            (None, Some(error), _) => Some(error.clone()),
            (None, None, Some(error)) => Some(format!("{} {error}", tr("ui.app.service_error"))),
            (None, None, None) => None,
        };
        if let Some(text) = banner {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py(px(6.))
                    .bg(c(theme::DANGER_BG))
                    .text_color(c(theme::DANGER))
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(div().flex_1().min_w_0().child(text))
                    .children(refused.then(|| {
                        icon_button(
                            "dismiss-banner",
                            AppIcon::Close,
                            tr("ui.lifecycle.notice.dismiss"),
                            IconBtnKind::Ghost,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.error = None;
                            cx.notify();
                        }))
                    })),
            );
        }
        root = root.children(sign_in::render(self, window, cx));
        root = root.child(div().flex_1().min_h_0().child(body));
        if self.project_menu {
            // The menu itself is drawn by the filter button, above this.
            root = root.child(
                div()
                    .id("project-menu-scrim")
                    .absolute()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.project_menu = false;
                        cx.notify();
                    })),
            );
        }
        if self.launch.is_some() {
            root = root.child(launch::render(self, cx));
        }
        if let Some(image) = self.lightbox.clone() {
            // Click anywhere closes it.
            root = root.child(
                div()
                    .id("lightbox")
                    .absolute()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_6()
                    .bg(gpui_kit::black().opacity(0.78))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lightbox = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(img(image).size_full().object_fit(ObjectFit::Contain)),
                    )
                    .child(
                        div()
                            .text_color(gpui_kit::white())
                            .text_size(px(theme::TEXT_SECONDARY))
                            .child(tr("ui.chats.image_close")),
                    ),
            );
        }
        if self.remove_project.is_some() {
            root = root.child(remove_project::render(self, cx));
        }
        if self.close_task.is_some() {
            root = root.child(close_task::render(self, cx));
        }
        if self.delete_task.is_some() {
            root = root.child(delete_task::render(self, cx));
        }
        if let Some(dialog) = crate::screens::description::delete_dialog(self, cx) {
            root = root.child(dialog);
        }
        if matches!(self.route, Route::Thread)
            && let Some(dialog) = thread::leave_dialog(self, cx)
        {
            root = root.child(dialog);
        }
        if let Some(guard) = settings::guard_overlay(self, cx) {
            root = root.child(guard);
        }
        if self.tooltip_gallery {
            root = root.child(crate::demo::tooltip_gallery(self));
        }
        // Cancel / go back: asked over the whole window, from the task only.
        if matches!(self.route, Route::Thread | Route::Cockpit)
            && let Some(confirm) = lifecycle::confirm_overlay(self, cx)
        {
            root = root.child(confirm);
        }
        if self.open_menu.is_some() {
            // Above the dialogs, whose forms have menus; the menu itself is drawn after it.
            root = root.child(
                div()
                    .id("menu-scrim")
                    .occlude()
                    .absolute()
                    .size_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.notify();
                    })),
            );
        }
        root
    }
}
