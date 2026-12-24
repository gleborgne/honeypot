//! A small window with a page, a dialog, one over it and a menu, played with the keyboard.

// `gpui_kit::*` has a `test` of its own.
use core::prelude::v1::test;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::test::{TestSupportExt, TestWindowExt};

use super::*;
use crate::components::{BtnKind, button, modal, modal_panel};

struct Page {
    root: FocusHandle,
    field: Entity<InputState>,
    menu_field: Entity<InputState>,
    /// The dialog has a field, after a button.
    with_field: bool,
    first: bool,
    second: bool,
    menu: bool,
    /// The control that opens the dialog is on the page.
    opener: bool,
    /// The buttons drawn so far.
    stops: HashMap<&'static str, FocusHandle>,
    /// What the buttons did.
    done: Vec<&'static str>,
}

impl Page {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.on_focus_lost(window, |_, window, cx| lost(window, cx))
            .detach();
        Self {
            root: cx.focus_handle(),
            field: cx.new(|cx| InputState::new(window, cx)),
            menu_field: cx.new(|cx| InputState::new(window, cx)),
            with_field: false,
            first: false,
            second: false,
            menu: false,
            opener: true,
            stops: HashMap::new(),
            done: Vec::new(),
        }
    }

    fn act(&mut self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let stop = || cx.focus_handle().tab_index(0).tab_stop(true);
        let handle = self.stops.entry(id).or_insert_with(stop).clone();
        button(id, id, BtnKind::Danger)
            .on_click(cx.listener(move |this, _, _, cx| {
                match id {
                    "open" => this.first = true,
                    "more" => this.second = true,
                    "menu" => this.menu = true,
                    _ => this.done.push(id),
                }
                cx.notify();
            }))
            .test_support()
            .track_focus(&handle)
            .into_any_element()
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        frame(&self.root, self.menu, window, cx);
        if window.focused(cx).is_none() {
            self.root.focus(window, cx);
        }
        let mut page = div()
            .id("page")
            .track_focus(&self.root)
            .relative()
            .size_full()
            .child(self.act("before", cx));
        if self.opener {
            page = page.child(self.act("open", cx));
        }
        page = page.child(self.act("menu", cx));
        if self.menu {
            page = page.child(Input::new(&self.menu_field).id("menu-field"));
        }
        if self.first {
            let mut panel = modal_panel(300.).child(self.act("delete", cx));
            if self.with_field {
                panel = panel.child(Input::new(&self.field).id("field"));
            }
            page = page.child(modal("first", panel.child(self.act("more", cx))));
        }
        if self.second {
            let panel = modal_panel(200.).child(self.act("leave", cx));
            page = page.child(modal("second", panel));
        }
        page
    }
}

/// The page in a window, and how to work on it.
struct Played<'a> {
    page: Entity<Page>,
    window: AnyWindowHandle,
    cx: &'a mut TestAppContext,
}

impl<'a> Played<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let (window, page) = cx.update(|cx| {
            let options = WindowOptions::default();
            let build = |window: &mut Window, cx: &mut App| cx.new(|cx| Page::new(window, cx));
            gpui_kit::open_window(options, cx, build).expect("a window")
        });
        let mut played = Self { page, window, cx };
        played.draw();
        played
    }

    fn on<R>(&mut self, work: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let work = |_: AnyView, window: &mut Window, cx: &mut App| work(window, cx);
        let result = self.cx.update_window(self.window, work);
        self.cx.run_until_parked();
        result.expect("the window")
    }

    /// The keyboard is given after a drawing, which draws again.
    fn draw(&mut self) {
        for _ in 0..3 {
            self.on(|window, cx| window.render_frame(cx));
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Page)) {
        let page = self.page.clone();
        self.on(|_, cx| {
            page.update(cx, |page, cx| {
                change(page);
                cx.notify();
            })
        });
        self.draw();
    }

    fn press(&mut self, key: &str) {
        self.on(|window, cx| window.press(key, cx));
        self.draw();
    }

    fn click(&mut self, id: &'static str) {
        self.on(|window, cx| window.click(id, cx));
        self.draw();
    }

    fn has_keyboard(&mut self, id: &'static str) -> bool {
        self.on(|window, _| window.try_find(id)?.focused()) == Some(true)
    }

    /// The layer `at`, from the lowest, has the keyboard itself: no control in it does.
    fn on_layer(&mut self, at: usize) -> bool {
        self.on(|window, cx| {
            let handle = read(window, cx).and_then(|st| st.open.get(at)?.handle.clone().into());
            handle.is_some_and(|handle: FocusHandle| handle.is_focused(window))
        })
    }

    fn done(&mut self) -> Vec<&'static str> {
        let page = self.page.clone();
        self.on(|_, cx| page.read(cx).done.clone())
    }
}

#[gpui_kit::test]
fn a_dialog_without_a_field_takes_the_keyboard_and_no_button_has_it(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    assert!(played.on_layer(0));
    played.press("enter");
    played.press("space");
    assert!(played.done().is_empty(), "nothing is deleted by a key");
}

#[gpui_kit::test]
fn a_dialog_with_a_field_starts_in_it_even_after_a_button(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|page| page.with_field = true);
    played.click("open");
    assert!(played.has_keyboard("field"));
}

#[gpui_kit::test]
fn a_field_that_comes_late_takes_the_keyboard_unless_it_moved(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    assert!(played.on_layer(0));
    played.on(|window, cx| filled("first", window, cx));
    played.change(|page| page.with_field = true);
    assert!(played.has_keyboard("field"));

    played.press("tab");
    assert!(played.has_keyboard("more"));
    played.on(|window, cx| filled("first", window, cx));
    played.draw();
    assert!(played.has_keyboard("more"));
}

#[gpui_kit::test]
fn tab_goes_around_in_the_dialog_both_ways(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    for (key, there) in [
        ("tab", "delete"),
        ("tab", "more"),
        ("tab", "delete"),
        ("shift-tab", "more"),
        ("shift-tab", "delete"),
    ] {
        played.press(key);
        assert!(played.has_keyboard(there), "{key} goes to {there}");
    }
    played.press("enter");
    assert_eq!(played.done(), ["delete"]);
}

#[gpui_kit::test]
fn the_control_that_opened_it_has_the_keyboard_again(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    played.press("tab");
    played.change(|page| page.first = false);
    assert!(played.has_keyboard("open"));
}

#[gpui_kit::test]
fn when_the_opener_is_gone_the_page_has_it_and_no_button(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    played.change(|page| page.opener = false);
    played.change(|page| page.first = false);
    let page = played.page.clone();
    assert!(played.on(|window, cx| page.read(cx).root.is_focused(window)));
}

#[gpui_kit::test]
fn a_dialog_over_another_gives_it_back_to_the_one_below(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    played.press("shift-tab");
    assert!(played.has_keyboard("more"));
    played.press("enter");
    assert!(played.on_layer(1));
    played.press("tab");
    assert!(played.has_keyboard("leave"));
    played.press("tab");
    assert!(played.has_keyboard("leave"), "Tab stays in the one on top");
    played.change(|page| page.second = false);
    assert!(played.has_keyboard("more"));
    played.change(|page| page.first = false);
    assert!(played.has_keyboard("open"));
}

#[gpui_kit::test]
fn both_go_at_once(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    played.change(|page| page.second = true);
    played.change(|page| (page.first, page.second) = (false, false));
    assert!(played.has_keyboard("open"));
}

#[gpui_kit::test]
fn one_that_the_app_opens_takes_it_and_gives_it_back(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.press("tab");
    assert!(played.has_keyboard("before"));
    played.change(|page| page.second = true);
    assert!(played.on_layer(0));
    played.press("enter");
    assert!(played.done().is_empty(), "the page behind hears nothing");
    played.change(|page| page.second = false);
    assert!(played.has_keyboard("before"));
}

#[gpui_kit::test]
fn a_menu_gives_it_back_to_its_button_and_so_does_a_dialog_it_opened(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("menu");
    let field = played
        .page
        .read_with(played.cx, |p, _| p.menu_field.clone());
    let write = |window: &mut Window, cx: &mut App| {
        field.update(cx, |field, cx| field.focus(window, cx));
    };
    played.on(write);
    played.draw();
    assert!(played.has_keyboard("menu-field"));
    played.change(|page| page.menu = false);
    assert!(played.has_keyboard("menu"));

    played.click("menu");
    played.on(write);
    played.draw();
    played.change(|page| (page.menu, page.second) = (false, true));
    assert!(played.on_layer(0));
    played.change(|page| page.second = false);
    assert!(played.has_keyboard("menu"));
}

#[gpui_kit::test]
fn the_page_can_say_where_to_come_back(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.click("open");
    let root = played
        .page
        .read_with(played.cx, |page, _| page.root.clone());
    played.on(|window, cx| come_back_to(&root, window, cx));
    played.change(|page| page.first = false);
    assert!(played.on(|window, _| root.is_focused(window)));
}

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("read folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// A dialog made by hand would leave the keyboard to the page behind it.
#[test]
fn nothing_covers_the_page_without_being_a_layer() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../honeypot-desktop/src");
    let mut files = Vec::new();
    sources(&app, &mut files);
    assert!(files.len() > 50, "the scan found {} files", files.len());
    let mut by_hand = Vec::new();
    for path in files {
        let text = std::fs::read_to_string(&path).expect("read source");
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (at, line) in lines.iter().enumerate() {
            // `colors.overlay` is what the kit is told.
            let shade = line.contains("theme::SCRIM")
                || line.contains("theme::scrim") && !line.starts_with("colors.overlay");
            // The chain of calls around the line. Menus are not dialogs: a click beside them
            // closes them, and that is what their cover is for.
            let start = (0..at).rev().find(|i| !lines[*i].starts_with('.'));
            let chain = lines[start.unwrap_or(0)..]
                .iter()
                .skip(1)
                .take_while(|line| line.starts_with('.'));
            let chain: Vec<&&str> = chain.collect();
            let covers = *line == ".occlude()"
                && chain.contains(&&".absolute()")
                && (chain.contains(&&".size_full()") || chain.contains(&&".inset_0()"))
                && !chain.contains(&&".id(\"menu-scrim\")");
            if shade || covers {
                by_hand.push(format!("{}:{}", path.display(), at + 1));
            }
        }
    }
    assert!(
        by_hand.is_empty(),
        "cover the page with `components::modal` or `layers::over`:\n{}",
        by_hand.join("\n")
    );
}
