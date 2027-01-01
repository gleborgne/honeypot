//! Draws the window: header, banner, the current screen, then menus and dialogs over it.

use std::mem::{Discriminant, discriminant};

use gpui_kit::*;

use super::{CloseDialog, KEY_CONTEXT, NavTarget, Route, Shell};
use crate::screens::{
    accounts, add_folder, agents, app_update, board, chats, close_task, cockpit, concierge, config,
    cut_notice, decision_queue, delete_task, global_settings, launch, lifecycle, new_task,
    onboarding, orchestrations, points, projects, remove_project, review, settings, sign_in,
    thread,
};
use crate::window_bar;
use honeypot_ui::i18n::tr;
use honeypot_ui::layers::{self, Shade};
use honeypot_ui::motion;
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones::Veils;

/// The page, as a view of its own: what is typed in a dialog over it, or the steps of an
/// animation, leave it as it was drawn. Observe the shell in one direction only: window.use_state
/// would also notify the shell on changes.
pub(crate) struct PageView {
    shell: WeakEntity<Shell>,
    veils: Veils,
    /// How many times it was made, for the tests.
    #[cfg(test)]
    pub(crate) drawn: usize,
}

impl PageView {
    pub(super) fn new(shell: &Entity<Shell>, veils: Veils, cx: &mut Context<Self>) -> Self {
        cx.observe(shell, |_, _, cx| cx.notify()).detach();
        Self {
            shell: shell.downgrade(),
            veils,
            #[cfg(test)]
            drawn: 0,
        }
    }
}

impl Render for PageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frames::page();
        let veils = self.veils.clone();
        // Its zones say again where they are.
        veils.clear();
        #[cfg(test)]
        {
            self.drawn += 1;
        }
        let drawn = self
            .shell
            .update(cx, |shell, cx| (shell.place(), shell.page(window, cx)));
        let (place, page) = drawn.unwrap_or_else(|_| (None, div().into_any_element()));
        veils.turning("page", place, theme::BG, page)
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::frames::start();
        crate::dictation::watch(self, window, cx);
        // The dialogs take the keyboard and give it back by themselves.
        let menu = self.project_menu || self.open_menu.is_some();
        layers::frame(&self.focus, menu, window, cx);
        // Keyboard shortcuts need focus inside the shell, at start too.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let mut root = div()
            .id("shell")
            .track_focus(&self.focus)
            .key_context(KEY_CONTEXT)
            // An update never closes the window under the hands of the person.
            .capture_key_down(|_, _, cx| cx.global::<crate::updates::Updater>().wrote())
            .on_action(cx.listener(|this, _: &CloseDialog, _, cx| {
                if this.close_top_dialog(cx) {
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
            .font_family(theme::sans())
            .text_size(theme::text_body());
        // The first-launch guide takes the whole window, with its own bar.
        if onboarding::shows_guide(self) {
            return self.guide(root, window, cx);
        }
        // Until the service answered once: its state (connecting, failed) and nothing else.
        if !self.shows_screens() {
            let startup = onboarding::render_startup(self, cx);
            return root
                .child(onboarding::minimal_header(self))
                .child(div().flex_1().min_h_0().child(startup))
                .children(window_bar::controls(window_bar::SLIM, theme::TEXT, window));
        }
        // A folder dropped there becomes a project: that is for the main window.
        if self.is_main() {
            root = add_folder::target(root, cx);
        }
        // The service came back while another root folder was being chosen.
        self.startup.choosing = false;
        let body = self.body(window, cx);
        self.overlays(root, body, window, cx)
    }
}

impl Shell {
    /// Someone writes in a dialog over a page that takes long to draw.
    pub(super) fn writes_over_page(&self) -> bool {
        (self.new_task.is_open() || self.points.writing() || self.prepare.dialog_open())
            && matches!(self.route, Route::Board | Route::Thread | Route::Projects)
    }

    /// What makes another page. Those of the Configuration stand beside the same list, which does
    /// not move: they fade by themselves.
    fn place(&self) -> Option<Discriminant<Route>> {
        Some(match NavTarget::of(&self.route) {
            NavTarget::Config => discriminant(&Route::Settings),
            _ => discriminant(&self.route),
        })
    }

    /// The page. While something covers it or moves over it, it is kept as it was drawn until the
    /// shell says that something changed.
    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (shell, veils) = (cx.entity(), self.veils.clone());
        let page = self
            .page_view
            .get_or_insert_with(|| cx.new(|cx| PageView::new(&shell, veils, cx)))
            .clone();
        let covered = self.writes_over_page() || layers::is_open(window, cx);
        // A layer that the page draws must be drawn each time, or it would count as gone.
        let moves = self.veils.is_moving() || motion::tip_is_moving(window, cx);
        let keeps = (covered || moves) && !layers::come_from(page.entity_id(), window, cx);
        if keeps {
            let whole = StyleRefinement::default().size_full();
            page.cached(whole).into_any_element()
        } else {
            page.into_any_element()
        }
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.route.clone() {
            Route::Board => board::render(self, window, cx),
            Route::Decisions => decision_queue::render(self, window, cx),
            Route::Thread => thread::render(self, window, cx),
            Route::Projects => projects::render(self, window, cx),
            Route::Cockpit => cockpit::render(self, window, cx),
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
            Route::Accounts => {
                let page = accounts::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Phones => {
                let page = global_settings::phones::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Dictation => {
                let page = crate::screens::dictation::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Machines => {
                let page = crate::screens::machines::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Roles => {
                let page = crate::screens::roles::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Shortcuts => {
                let page = crate::screens::shortcuts::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Appearance => {
                let page = crate::screens::appearance::render(self, cx);
                config::render(self, page, window, cx)
            }
            Route::Concierge => {
                let page = concierge::render(self, window, cx);
                config::render(self, page, window, cx)
            }
            Route::Chats => chats::render(self, window, cx),
        }
    }

    fn overlays(
        &mut self,
        mut root: Stateful<Div>,
        body: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        root = match self.only {
            Some(_) => root.child(self.task_bar(cx)),
            None => root.child(self.header(window.viewport_size().width, cx)),
        };
        if !self.update.is_installing() {
            root = root.children(super::banner::render(&self.store, cx));
        }
        // The Board has it under its title.
        if self.route != Route::Board {
            root = root.children(cut_notice::strip(self, cx));
        }
        root = root.children(sign_in::render(self, window, cx));
        root = root.children(decision_queue::bar(self, cx));
        root = root.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(body)
                .child(self.veils.view())
                .children(new_task::said(self, cx)),
        );
        if !self.startup.ready {
            root = root.child(super::status_bar::render(self, cx));
            root = root.children(super::status_bar::details(self, window, cx));
        }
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
        // What it opens is drawn over it.
        if self.sheets.is_open() {
            root = root.child(crate::screens::project_sheet::render(self, window, cx));
        }
        if self.launch.is_some() {
            root = root.child(launch::render(self, window, cx));
        }
        root = root.children(match self.route {
            Route::Agents => agents::dialogs(self, cx),
            Route::Orchestrations => orchestrations::dialogs(self, cx),
            _ => None,
        });
        if self.route == Route::Chats {
            root = root.children(chats::dialog(self, cx));
        }
        if self.route == Route::Phones {
            root = root.children(global_settings::phones::dialogs(self, cx));
        }
        root = root.children(settings::render_dialog(self, cx));
        root = root.children(crate::screens::prepare::dialog::render(self, window, cx));
        root = root.children(crate::screens::accounts::render_dialog(self, cx));
        root = root.children(crate::screens::machines::render_dialog(self, cx));
        if self.remove_project.is_some() {
            root = root.child(remove_project::render(self, cx));
        }
        root = root.children(crate::screens::to_try::render(self, window, cx));
        if self.close_task.is_some() {
            root = root.child(close_task::render(self, window, cx));
        }
        if self.delete_task.is_some() {
            root = root.child(delete_task::render(self, cx));
        }
        root = root.children(crate::screens::pull_request::render(self, window, cx));
        root = root.children(crate::screens::group_actions::render(self, cx));
        root = root.children(crate::screens::group_actions::cleanup::render(self, cx));
        if let Some(dialog) = crate::screens::description::delete_dialog(self, cx) {
            root = root.child(dialog);
        }
        if matches!(self.route, Route::Thread)
            && let Some(dialog) =
                thread::leave_dialog(self, cx).or_else(|| thread::notes_dialog(self, cx))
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
        if self.new_task.is_open() {
            root = root.child(new_task::render(self, window, cx));
        }
        root = root.children(points::editor(self, window, cx));
        root = root.children(points::note(self, window, cx));
        root = root.children(points::to_task(self, cx));
        root = root.children(crate::screens::code_changed::render(self, window, cx));
        root = root.children(app_update::dialog(self, cx));
        if self.palette.open {
            root = root.child(crate::screens::command_palette::render(self, cx));
        }
        // A folder can be dropped beside the new task, and a picture enlarged from it.
        root = root.children(add_folder::hint(self, cx));
        root = root.children(add_folder::render(self, cx));
        root = root.children(crate::screens::appearance::render_dialog(self, cx));
        if let Some(image) = self.lightbox.clone() {
            // Click anywhere closes it.
            root = root.child(layers::over("lightbox", Shade::Picture, |layer| {
                layer
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_6()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lightbox = None;
                        cx.notify();
                    }))
                    .child(
                        // The image is out of the flow: in it, a percentage height is not known yet
                        // and GPUI works it out from the width, so a tall image leaves the window.
                        div().relative().flex_1().min_h_0().w_full().child(
                            img(image)
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                    )
                    .child(
                        div()
                            .text_color(c(theme::ON_SCRIM))
                            .text_size(theme::text_secondary())
                            .child(tr("ui.chats.image_close")),
                    )
            }));
        }
        // Asked from the tray too, whatever is on screen.
        root = root.children(thread::quit_dialog(self, cx));
        // The microphone is open: it always shows.
        root = root.children(crate::dictation::sign(self, cx));
        // Above the dialogs, whose forms have menus.
        root = root.children(self.menu_scrim(cx));
        let height = match self.only {
            Some(_) => window_bar::SLIM,
            None => window_bar::HEADER,
        };
        root.children(window_bar::controls(height, theme::TEXT, window))
            .children(crate::frames::end(self.board.scroll()))
    }
}

impl Shell {
    fn guide(
        &mut self,
        root: Stateful<Div>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The welcome page is honey in both themes: its buttons are dark in both.
        let ink = if self.startup.step == onboarding::Step::Welcome {
            theme::ON_ACCENT
        } else {
            theme::TEXT
        };
        let page = onboarding::render_guide(self, window, cx);
        add_folder::target(root.bg(c(theme::HONEY_PAGE)), cx)
            .child(page)
            .children(add_folder::hint(self, cx))
            .children(thread::quit_dialog(self, cx))
            .children(self.menu_scrim(cx))
            .children(window_bar::controls(window_bar::SLIM, ink, window))
    }

    /// Behind an open menu: a click anywhere closes it. The menu itself is drawn after it.
    fn menu_scrim(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.open_menu.is_some().then(|| {
            div()
                .id("menu-scrim")
                .occlude()
                .absolute()
                .size_full()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_menu = None;
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, _, cx| {
                        this.open_menu = None;
                        cx.notify();
                    }),
                )
        })
    }
}
