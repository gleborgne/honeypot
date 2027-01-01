//! The Configuration section (DESIGN.md "Navigation"): a sub-navigation on the left, then one of
//! the pages: projects (`settings.rs`), agents (`agents.rs`), the model of each role (`roles.rs`), orchestrations
//! (`orchestrations.rs`), the accounts (`accounts.rs`), this machine (`global_settings.rs`), the
//! other ones (`machines.rs`), the dictation (`dictation.rs`), the
//! look of the app (`appearance.rs`) and the concierge (`concierge.rs`). This module only draws the sub-navigation around the page.

use gpui_kit::*;

use crate::app::{Route, Shell};
use crate::screens::settings;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};

/// Below this window width the sub-navigation is narrower.
const LARGE_WINDOW: f32 = 1400.;

/// A page of the section: `(element id, label key, icon, route)`.
const PAGES: [(&str, &str, AppIcon, ConfigPage); 12] = [
    (
        "config-projects",
        "ui.settings.tab.projects",
        AppIcon::Folder,
        ConfigPage::Projects,
    ),
    (
        "config-agents",
        "ui.nav.agents",
        AppIcon::Agent,
        ConfigPage::Agents,
    ),
    (
        "config-roles",
        "ui.roles.title",
        AppIcon::Team,
        ConfigPage::Roles,
    ),
    (
        "config-orchestrations",
        "ui.nav.orchestrations",
        AppIcon::Workflow,
        ConfigPage::Orchestrations,
    ),
    (
        "config-accounts",
        "ui.accounts.title",
        AppIcon::Accounts,
        ConfigPage::Accounts,
    ),
    (
        "config-machine",
        "ui.settings.tab.machine",
        AppIcon::Machine,
        ConfigPage::Machine,
    ),
    (
        "config-machines",
        "ui.config.machines",
        AppIcon::Server,
        ConfigPage::Machines,
    ),
    (
        "config-phones",
        "phones.nav",
        AppIcon::Phone,
        ConfigPage::Phones,
    ),
    (
        "config-dictation",
        "ui.dictation.title",
        AppIcon::Mic,
        ConfigPage::Dictation,
    ),
    (
        "config-shortcuts",
        "ui.keys.title",
        AppIcon::Shortcuts,
        ConfigPage::Shortcuts,
    ),
    (
        "config-appearance",
        "ui.appearance.title",
        AppIcon::Appearance,
        ConfigPage::Appearance,
    ),
    (
        "config-concierge",
        "ui.concierge.nav",
        AppIcon::Concierge,
        ConfigPage::Concierge,
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfigPage {
    Projects,
    Agents,
    Roles,
    Orchestrations,
    Accounts,
    Machine,
    Machines,
    Phones,
    Dictation,
    Shortcuts,
    Appearance,
    Concierge,
}

impl ConfigPage {
    fn route(self) -> Route {
        match self {
            Self::Projects => Route::Settings,
            Self::Agents => Route::Agents,
            Self::Roles => Route::Roles,
            Self::Orchestrations => Route::Orchestrations,
            Self::Accounts => Route::Accounts,
            Self::Machine => Route::GlobalSettings,
            Self::Machines => Route::Machines,
            Self::Phones => Route::Phones,
            Self::Dictation => Route::Dictation,
            Self::Shortcuts => Route::Shortcuts,
            Self::Appearance => Route::Appearance,
            Self::Concierge => Route::Concierge,
        }
    }
}

/// The sub-navigation, then `page` (already drawn by its own screen).
pub fn render(
    shell: &mut Shell,
    page: AnyElement,
    window: &Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let width = if viewport_width(window) < LARGE_WINDOW {
        168.
    } else {
        208.
    };
    let mut nav = div()
        .id("config-nav")
        .flex()
        .flex_col()
        .flex_none()
        .gap_0p5()
        .w(px(width))
        .h_full()
        .px_2()
        .py_4()
        .bg(c(theme::SURFACE_SOFT))
        .border_r_1()
        .border_color(c(theme::BORDER))
        .role(Role::TabList)
        .child(
            div()
                .px_2()
                .pb_2()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.nav.config")),
        );
    for (id, key, name, target) in PAGES {
        let route = target.route();
        let selected = shell.route == route;
        let label = tr(key);
        let mut item = div()
            .id(id)
            .flex()
            .items_center()
            .gap_2()
            .h(px(32.))
            .px_2()
            .rounded(theme::radius_small())
            .text_size(theme::text_secondary())
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .overflow_hidden()
            .cursor_pointer()
            .role(Role::Tab)
            .aria_label(label.clone())
            .on_click(cx.listener(move |this, _, window, cx| {
                // Pressed again from a project, "Projects" goes back to their list.
                if route == Route::Settings && this.route == route {
                    settings::to_list(this, window, cx)
                } else {
                    this.go(route.clone(), window, cx)
                }
            }))
            .child(icon(name, ICON))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label),
            );
        item = if selected {
            item.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT))
        } else {
            item.text_color(c(theme::TEXT_SUBTLE))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)).text_color(c(theme::TEXT)))
        };
        nav = nav.child(focusable(item));
    }
    // These pages show what one project sees; the others choose their project themselves.
    if matches!(shell.route, Route::Agents | Route::Orchestrations) {
        nav = nav.child(div().pt_4().child(shell.project_filter(false, cx)));
    }
    // In "Projects": the list, one project, or a new one.
    let project =
        (shell.route == Route::Settings).then(|| (shell.project.clone(), shell.settings.creates()));
    let shows = (std::mem::discriminant(&shell.route), project);
    let page = div().flex_1().min_w_0().h_full().child(page);
    div()
        .size_full()
        .flex()
        .child(nav)
        .child((shell.veils).turning("config-page", shows, theme::BG, page))
        .into_any_element()
}
