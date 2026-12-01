//! HoneyPot desktop: THROWAWAY GPUI prototype (milestone 1). See README.md and PROTOTYPE_REPORT.md.

mod data;
mod diff_view;
mod kanban_view;
mod log_view;
mod theme;

use data::{DiffLine, make_diff};
use diff_view::DiffView;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::*;
use kanban_view::KanbanView;
use log_view::{LogStore, LogView, start_producer};
use std::rc::Rc;
use std::time::Duration;
use theme::*;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

/// App-level state that outlives any window (the process keeps running with only the tray).
#[derive(Clone)]
struct AppState {
    log: Entity<LogStore>,
    diff: Rc<Vec<DiffLine>>,
}

impl Global for AppState {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Log,
    Diff,
    Kanban,
}

struct Shell {
    /// Needed so that key dispatch (Ctrl+C copy) passes through gpui-base `Root`.
    focus: FocusHandle,
    tab: Tab,
    log: Entity<LogView>,
    diff: Entity<DiffView>,
    kanban: Entity<KanbanView>,
}

impl Shell {
    fn new(state: AppState, cx: &mut Context<Self>) -> Self {
        let tab = match std::env::var("HP_TAB").as_deref() {
            Ok("diff") => Tab::Diff,
            Ok("kanban") => Tab::Kanban,
            _ => Tab::Log,
        };
        Self {
            focus: cx.focus_handle(),
            tab,
            log: cx.new(|cx| LogView::new(state.log.clone(), cx)),
            diff: cx.new(|_| DiffView::new(state.diff.clone())),
            kanban: cx.new(|_| KanbanView::new()),
        }
    }

    fn nav_button(&self, id: &'static str, label: &'static str, tab: Tab, cx: &mut Context<Self>) -> impl IntoElement {
        Button::new(id)
            .ghost()
            .w_full()
            .label(label)
            .selected(self.tab == tab)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.tab = tab;
                cx.notify();
            }))
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyView = match self.tab {
            Tab::Log => self.log.clone().into(),
            Tab::Diff => self.diff.clone().into(),
            Tab::Kanban => self.kanban.clone().into(),
        };
        div()
            .id("shell")
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| this.focus.focus(window, cx)))
            .size_full()
            .flex()
            .bg(c(BG))
            .text_color(c(INK))
            .font_family(SANS)
            .text_size(px(14.))
            .child(
                div()
                    .w(px(220.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .border_r_1()
                    .border_color(c(BORDER))
                    .child(div().mb_2().text_size(px(18.)).font_weight(FontWeight::BOLD).child("HoneyPot"))
                    .child(self.nav_button("nav-log", "Journal en direct", Tab::Log, cx))
                    .child(self.nav_button("nav-diff", "Relecture (diff)", Tab::Diff, cx))
                    .child(self.nav_button("nav-kanban", "Kanban", Tab::Kanban, cx)),
            )
            .child(div().flex_1().min_w_0().h_full().child(content))
    }
}

/// Opens the main window, or brings it to the front if it already exists.
fn show_window(cx: &mut App) {
    if let Some(handle) = cx.windows().into_iter().next() {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let state = cx.global::<AppState>().clone();
    let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some("HoneyPot".into()), ..Default::default() }),
        ..Default::default()
    };
    let _ = gpui_kit::open_window(options, cx, |_, cx| cx.new(|cx| Shell::new(state, cx)));
    cx.activate(true);
}

/// A 32x32 amber disc: placeholder tray icon generated at runtime.
fn tray_icon_image() -> Icon {
    let (w, h) = (32u32, 32u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            let px = if d < 12.0 { [0xE9, 0xA4, 0x22, 0xFF] } else if d < 14.0 { [0x1C, 0x1B, 0x19, 0xFF] } else { [0, 0, 0, 0] };
            rgba.extend_from_slice(&px);
        }
    }
    Icon::from_rgba(rgba, w, h).expect("valid icon buffer")
}

fn main() {
    // Explicit quit: closing the last window must NOT end the process (the tray keeps it alive).
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx| {
            gpui_kit::init(cx);

            let log = cx.new(|_| LogStore::new());
            let producer = start_producer(&log, cx);
            producer.detach();
            cx.set_global(AppState { log, diff: Rc::new(make_diff(1000)) });

            // System tray: created on the main (message pump) thread, owned by the process.
            let menu = Menu::new();
            let show_item = MenuItem::new("Afficher HoneyPot", true, None);
            let quit_item = MenuItem::new("Quitter", true, None);
            menu.append_items(&[&show_item, &quit_item]).expect("tray menu");
            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("HoneyPot")
                .with_icon(tray_icon_image())
                .build()
                .expect("tray icon");
            let (show_id, quit_id) = (show_item.id().clone(), quit_item.id().clone());

            // Poll tray/menu events from the tray-icon channels.
            cx.spawn(async move |cx| {
                let _tray = tray; // keep the tray icon alive for the process lifetime
                loop {
                    cx.background_executor().timer(Duration::from_millis(100)).await;
                    while let Ok(ev) = MenuEvent::receiver().try_recv() {
                        if ev.id == show_id {
                            cx.update(show_window);
                        } else if ev.id == quit_id {
                            cx.update(|cx| cx.quit());
                        }
                    }
                    while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                        if matches!(ev, TrayIconEvent::DoubleClick { .. }) {
                            cx.update(show_window);
                        }
                    }
                }
            })
            .detach();

            show_window(cx);
        });
}
