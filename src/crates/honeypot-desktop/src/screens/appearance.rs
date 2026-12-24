//! The Appearance page of the Configuration: the look of the app, one tile for each theme. A
//! click applies it at once, and this machine remembers it. A theme can be exported to a file,
//! imported from one (`appearance/requests.rs`), and an imported one deleted.

use gpui_kit::*;

use crate::app::Shell;
use crate::appearance;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c, raw};
use honeypot_view::appearance::Appearance;
use honeypot_view::theme::Theme;
use honeypot_view::theme_library::Saved;

mod requests;

const TILE_WIDTH: f32 = 184.;
const PREVIEW_HEIGHT: f32 = 96.;

#[derive(Default)]
pub struct AppearanceState {
    /// The files of the library, read when the page opens.
    saved: Vec<Saved>,
    /// What the last import, export or deletion gave.
    said: Option<Result<SharedString, SharedString>>,
    deleting: Option<Deleting>,
}

/// "Delete this theme?".
struct Deleting {
    id: String,
    name: SharedString,
}

impl AppearanceState {
    pub fn enter(&mut self, cx: &App) {
        self.said = None;
        self.read_again(cx);
    }

    fn read_again(&mut self, cx: &App) {
        self.saved = appearance::library(cx).list();
    }
}

pub fn close_dialog(shell: &mut Shell) -> bool {
    shell.appearance.deleting.take().is_some()
}

/// The app in small, drawn with `theme` and not with the active one.
fn preview(theme: &Theme) -> Div {
    let line = |width: f32, color: theme::Color| {
        div()
            .h(px(5.))
            .w(relative(width))
            .rounded_full()
            .bg(raw(theme.color(color)))
    };
    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .p_2()
        .bg(raw(theme.color(theme::BG)))
        .child(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(7.))
                .p_2()
                .overflow_hidden()
                .rounded(theme::radius_tiny())
                .border_1()
                .border_color(raw(theme.color(theme::BORDER)))
                .bg(raw(theme.color(theme::SURFACE)))
                .child(line(0.6, theme::TEXT))
                .child(line(0.9, theme::TEXT_SUBTLE))
                .child(line(0.75, theme::TEXT_SUBTLE))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(line(0.25, theme::ACCENT))
                        .child(line(0.25, theme::RUNNING)),
                ),
        )
}

/// The app in small with this theme; `None`: half light, half dark, as the system decides.
pub(crate) fn picture(theme: Option<&Theme>) -> Div {
    let corner = theme::radius_small();
    let picture = div()
        .flex()
        .h(px(PREVIEW_HEIGHT))
        .rounded(corner)
        .border_1()
        .border_color(c(theme::BORDER));
    match theme {
        Some(theme) => picture.child(preview(theme).rounded(corner)),
        None => picture
            .child(preview(&Theme::light()).rounded_l(corner))
            .child(preview(&Theme::dark()).rounded_r(corner)),
    }
}

/// A theme to choose.
struct Tile {
    choice: Appearance,
    name: SharedString,
    /// `None`: light or dark, as the system.
    theme: Option<Theme>,
}

fn tiles(saved: &[Saved]) -> Vec<Tile> {
    let own = |choice, name, theme| Tile {
        choice,
        name: tr(name),
        theme,
    };
    let mut tiles = vec![
        own(Appearance::System, "ui.appearance.system", None),
        own(
            Appearance::Light,
            "ui.appearance.light",
            Some(Theme::light()),
        ),
        own(Appearance::Dark, "ui.appearance.dark", Some(Theme::dark())),
    ];
    tiles.extend(saved.iter().filter_map(|saved| {
        let file = saved.file.as_ref().ok()?;
        Some(Tile {
            choice: Appearance::Imported(saved.id.clone()),
            name: file.name.clone().into(),
            theme: Some(file.theme.clone()),
        })
    }));
    tiles
}

fn delete_button(id: &str, name: SharedString, cx: &mut Context<Shell>) -> Stateful<Div> {
    let theme_id = id.to_owned();
    icon_button(
        SharedString::from(format!("appearance-delete-{id}")),
        AppIcon::Trash,
        trf("ui.appearance.delete", &[("name", name.to_string())]),
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        cx.stop_propagation();
        shell.appearance.deleting = Some(Deleting {
            id: theme_id.clone(),
            name: name.clone(),
        });
        cx.notify();
    }))
}

fn export_button(
    choice: &Appearance,
    name: SharedString,
    theme: Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    icon_button(
        SharedString::from(format!("appearance-export-{choice:?}")),
        AppIcon::Export,
        trf("ui.appearance.export", &[("name", name.to_string())]),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |_, _, window, cx| {
        cx.stop_propagation();
        requests::export(name.clone(), &theme, window, cx);
    }))
}

fn draw(tile: Tile, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let Tile {
        choice,
        name,
        theme,
    } = tile;
    let picture = picture(theme.as_ref());
    let mark = if selected {
        AppIcon::CircleCheck
    } else {
        AppIcon::CircleTodo
    };
    let mut line = div()
        .flex()
        .items_center()
        .gap_1()
        .h(px(ICON_BUTTON))
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::MEDIUM)
        .child(icon(mark, ICON))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl_1()
                .truncate()
                .child(name.clone()),
        );
    if let Some(theme) = theme {
        line = line.child(export_button(&choice, name.clone(), theme, cx));
    }
    if let Appearance::Imported(id) = &choice {
        line = line.child(delete_button(id, name.clone(), cx));
    }
    let tile = div()
        .id(SharedString::from(format!("appearance-{choice:?}")))
        .flex()
        .flex_col()
        .gap_1()
        .w(px(TILE_WIDTH))
        .p_2()
        .rounded(theme::radius())
        .border_1()
        .cursor_pointer()
        .role(Role::RadioButton)
        .aria_label(name)
        .aria_selected(selected)
        .child(picture)
        .child(line)
        .on_click(cx.listener(move |_, _, window, cx| {
            appearance::choose(choice.clone(), window, cx);
        }));
    focusable(if selected {
        tile.bg(c(theme::SURFACE_MUTED))
            .border_color(c(theme::TEXT))
    } else {
        tile.border_color(c(theme::BORDER))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    })
}

/// A file of the library that does not read: why, and a way to be rid of it.
fn broken(id: &str, why: String, cx: &mut Context<Shell>) -> Div {
    let file = format!("{id}.yaml");
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(icon(AppIcon::Failure, ICON))
        .child(div().flex_1().min_w_0().child(trf(
            "ui.appearance.broken",
            &[("file", file.clone()), ("why", why)],
        )))
        .child(delete_button(id, file.into(), cx))
}

fn themes_card(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let st = &shell.appearance;
    let chosen = appearance::chosen(cx);
    let mut choices = div().flex().flex_wrap().gap_3();
    for tile in tiles(&st.saved) {
        let selected = tile.choice == chosen;
        choices = choices.child(draw(tile, selected, cx));
    }
    let import = button_with_icon(
        "appearance-import",
        AppIcon::Import,
        tr("ui.appearance.import"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|_, _, window, cx| requests::import(window, cx)));
    let mut panel = card()
        .p_4()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section_label(tr("ui.appearance.themes")))
                .child(import),
        )
        .child(choices);
    if let Some(said) = &st.said {
        let (color, text) = match said {
            Ok(text) => (theme::SUCCESS_TEXT, text),
            Err(text) => (theme::DANGER, text),
        };
        panel = panel.child(
            div()
                .text_size(theme::text_secondary())
                .text_color(c(color))
                .child(text.clone()),
        );
    }
    for saved in &st.saved {
        if let Err(e) = &saved.file {
            panel = panel.child(broken(&saved.id, e.message(), cx));
        }
    }
    panel
        .child(muted(tr("ui.appearance.system.help")))
        .child(muted(tr("ui.appearance.import.help")))
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(page_title(tr("ui.appearance.title")))
        .child(muted(tr("ui.appearance.subtitle")))
        .child(themes_card(shell, cx));
    div()
        .id("appearance")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}

/// "Delete this theme?", over the whole window.
pub fn render_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let deleting = shell.appearance.deleting.as_ref()?;
    let title = trf(
        "ui.appearance.delete.title",
        &[("name", deleting.name.to_string())],
    );
    let close = |shell: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        close_dialog(shell);
        cx.notify();
    };
    let mut panel = modal_panel(460.)
        .child(dialog_title(
            title,
            dialog_close("appearance-delete-x", true).on_click(cx.listener(close)),
        ))
        .child(div().child(tr("ui.appearance.delete.body")));
    if appearance::chosen(cx) == Appearance::Imported(deleting.id.clone()) {
        panel = panel.child(div().child(tr("ui.appearance.delete.active")));
    }
    let cancel = button(
        "appearance-delete-cancel",
        tr("ui.appearance.delete.cancel"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(close));
    let go = button(
        "appearance-delete-go",
        tr("ui.appearance.delete.go"),
        BtnKind::Danger,
    )
    .on_click(cx.listener(|shell, _, window, cx| requests::delete(shell, window, cx)));
    let buttons = div().flex().justify_end().gap_2().child(cancel).child(go);
    Some(modal("appearance-delete-scrim", panel.child(buttons)))
}
