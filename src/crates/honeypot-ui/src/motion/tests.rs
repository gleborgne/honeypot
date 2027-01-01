//! A window as the app makes it: a page kept while something covers it, a dialog and a menu.

// `gpui_kit::*` has a `test` of its own.
use core::prelude::v1::test;
use std::cell::RefCell;

use gpui_kit::test::{TestSupportExt, TestWindowExt};

use super::*;
use crate::components::{BtnKind, button, modal, modal_at_once, modal_panel};
use crate::floating::floating;
use crate::layers;

/// How much of each thing shows, one value for each drawing.
type Shown = Rc<RefCell<Vec<f32>>>;

struct Page {
    drawn: usize,
    menu: bool,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        let menu = self.menu.then(|| {
            let list = div().id("menu").size(px(50.)).test_support();
            floating(Anchor::TopLeft, list)
        });
        div().id("page").size_full().children(menu)
    }
}

struct Main {
    root: FocusHandle,
    page: Entity<Page>,
    dialog: Option<&'static str>,
    palette: bool,
    probe: bool,
    shown: Shown,
    clicks: usize,
    drawn: usize,
    veil: Veil,
}

impl Render for Main {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        layers::frame(&self.root, false, window, cx);
        let keeps = layers::is_open(window, cx) || self.veil.is_moving();
        let page = if keeps {
            let whole = StyleRefinement::default().size_full();
            self.page.clone().cached(whole).into_any_element()
        } else {
            self.page.clone().into_any_element()
        };
        let mut all = div().id("main").track_focus(&self.root).size_full();
        all = all.child(page).children(self.veil.view(black()));
        if let Some(name) = self.dialog {
            let ok = button("ok", "ok", BtnKind::Primary).on_click(cx.listener(|this, _, _, _| {
                this.clicks += 1;
            }));
            all = all.child(modal(name, modal_panel(200.).child(ok.test_support())));
        }
        if self.palette {
            all = all.child(modal_at_once("palette", modal_panel(200.)));
        }
        if self.probe {
            let shown = self.shown.clone();
            all = all.child(build("probe", DIALOG, move |part| {
                shown.borrow_mut().push(part);
                div().id("probe-content").size(px(10.)).into_any_element()
            }));
        }
        all
    }
}

struct Played<'a> {
    main: Entity<Main>,
    window: AnyWindowHandle,
    cx: &'a mut TestAppContext,
}

impl<'a> Played<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let (window, main) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                let page = cx.new(|_| Page {
                    drawn: 0,
                    menu: false,
                });
                cx.new(|cx| Main {
                    root: cx.focus_handle(),
                    page,
                    dialog: None,
                    palette: false,
                    probe: false,
                    shown: Shown::default(),
                    clicks: 0,
                    drawn: 0,
                    veil: Veil::default(),
                })
            })
            .expect("a window")
        });
        cx.run_until_parked();
        Self { main, window, cx }
    }

    fn on<R>(&mut self, work: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        let work = |_: AnyView, window: &mut Window, cx: &mut App| work(window, cx);
        let result = self.cx.update_window(self.window, work);
        self.cx.run_until_parked();
        result.expect("the window")
    }

    fn change(&mut self, change: impl FnOnce(&mut Main, &mut Context<Main>)) {
        let main = self.main.clone();
        self.on(|_, cx| {
            main.update(cx, |main, cx| {
                change(main, cx);
                cx.notify();
            })
        });
    }

    /// One frame of the screen, `after` the one before. How many things asked for it.
    fn step(&mut self, after: u64) -> usize {
        let clock = self.cx.executor();
        clock.advance_clock(Duration::from_millis(after));
        self.on(|window, cx| window.simulate_next_frame(cx))
    }

    /// Until nothing asks for a frame.
    fn finish(&mut self) -> usize {
        (0..100).take_while(|_| self.step(16) > 0).count()
    }

    fn page_drawn(&mut self) -> usize {
        let main = self.main.clone();
        self.on(|_, cx| main.read(cx).page.read(cx).drawn)
    }

    fn drawn(&mut self) -> usize {
        let main = self.main.clone();
        self.on(|_, cx| main.read(cx).drawn)
    }

    fn top(&mut self, id: &'static str) -> Pixels {
        self.on(|window, _| window.find(id).bounds().origin.y)
    }
}

#[gpui_kit::test]
fn it_starts_hidden_slows_down_and_stops_asking_for_frames(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, _| main.probe = true);
    let frames = played.finish();
    assert!((10..14).contains(&frames), "{frames} frames for 160 ms");
    let main = played.main.clone();
    let shown = played.on(|_, cx| main.read(cx).shown.borrow().clone());
    assert_eq!((shown[0], shown.last()), (0., Some(&1.)));
    assert!(shown.is_sorted(), "{shown:?}");
    assert!(shown[2] - shown[1] > shown[8] - shown[7], "{shown:?}");
    // Drawn again later, it does not start again.
    played.change(|_, _| {});
    assert_eq!(played.step(16), 0);
}

#[gpui_kit::test]
fn with_reduced_motion_everything_is_at_its_end_at_once(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.on(|_, cx| cx.set_reduce_motion(true));
    played.change(|main, cx| {
        (main.probe, main.dialog) = (true, Some("dialog"));
        main.veil.turn(cx);
        assert!(!main.veil.is_moving());
    });
    let main = played.main.clone();
    let shown = played.on(|_, cx| main.read(cx).shown.borrow().clone());
    assert!(shown.iter().all(|part| *part == 1.), "{shown:?}");
    let top = played.top("ok");
    assert_eq!(played.finish(), 0, "no frame is asked for");
    assert_eq!(played.top("ok"), top);
}

#[gpui_kit::test]
fn a_dialog_that_opens_does_not_draw_the_page_again(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, _| main.dialog = Some("dialog"));
    let start = played.top("ok");
    // Once more to keep it, the first time it is covered.
    played.step(16);
    let (page, main) = (played.page_drawn(), played.drawn());
    let frames = played.finish();
    assert!(frames > 5, "{frames}");
    assert!(played.drawn() - main >= frames - 1, "the dialog moves");
    assert_eq!(played.page_drawn(), page, "the page does not");
    assert_eq!(start - played.top("ok"), px(DIALOG.rise));
}

#[gpui_kit::test]
fn a_dialog_hears_the_keyboard_and_the_mouse_from_its_first_drawing(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, _| main.dialog = Some("dialog"));
    // No time went by: nothing of it shows yet.
    played.on(|window, cx| {
        assert!(layers::is_top("dialog", window, cx));
        window.click("ok", cx);
    });
    let main = played.main.clone();
    assert_eq!(played.on(|_, cx| main.read(cx).clicks), 1);
    played.on(|window, cx| {
        let root = main.read(cx).root.clone();
        assert!(!root.is_focused(window) && root.contains_focused(window, cx));
        window.press("tab", cx);
        window.press("enter", cx);
    });
    assert_eq!(played.on(|_, cx| main.read(cx).clicks), 2);
}

#[gpui_kit::test]
fn a_dialog_goes_at_once_and_appears_again(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, _| main.dialog = Some("dialog"));
    let start = played.top("ok");
    played.finish();
    played.change(|main, _| main.dialog = None);
    assert!(played.on(|window, _| window.try_find("ok").is_none()));
    played.change(|main, _| main.dialog = Some("dialog"));
    assert_eq!(played.top("ok"), start);
}

#[gpui_kit::test]
fn the_next_step_of_a_dialog_and_the_palette_are_there_at_once(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, _| main.palette = true);
    assert_eq!(played.finish(), 0, "the palette does not move");
    played.change(|main, _| (main.palette, main.dialog) = (false, Some("dialog")));
    assert_eq!(played.finish(), 0, "it takes the place of another one");
}

#[gpui_kit::test]
fn a_menu_of_the_page_comes_down_then_stops(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    played.change(|main, cx| main.page.update(cx, |page, _| page.menu = true));
    let start = played.top("menu");
    let frames = played.finish();
    assert!((6..11).contains(&frames), "{frames} frames for 110 ms");
    assert_eq!(played.top("menu") - start, px(-MENU.rise));
}

#[gpui_kit::test]
fn a_page_appears_without_being_drawn_at_each_step(cx: &mut TestAppContext) {
    let mut played = Played::new(cx);
    let before = played.page_drawn();
    played.change(|main, cx| main.veil.turn(cx));
    let frames = played.finish();
    assert!((7..12).contains(&frames), "{frames} frames for 120 ms");
    // To show it, then once more when it is no longer kept.
    assert_eq!(played.page_drawn() - before, 2);
}
