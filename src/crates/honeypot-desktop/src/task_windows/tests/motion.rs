//! What appears over a page, and the page itself, do not make the page again at each step.

// `gpui_kit::*` has a `test` of its own.
use core::prelude::v1::test;

use honeypot_view::tabs::Tab;

use super::*;

impl Played<'_> {
    /// The frames of the screen until nothing asks for one, or for a quarter of a second: what
    /// turns on a page never stops.
    fn frames(&mut self, window: &Shown) -> usize {
        let mut frames = 0;
        for _ in 0..16 {
            self.cx.executor().advance_clock(Duration::from_millis(15));
            let asked = self.on(window, |_, window, cx| window.simulate_next_frame(cx));
            frames += usize::from(asked > 0);
        }
        frames
    }

    /// Nothing moves any more, and nothing just did.
    fn rest(&mut self, window: &Shown) {
        self.frames(window);
        self.settle();
        self.frames(window);
    }

    fn moves(&mut self, window: &Shown) -> bool {
        self.on(window, |shell, _, _| shell.veils.is_moving())
    }

    fn page_drawn(&mut self, window: &Shown) -> usize {
        self.on(window, |shell, _, cx| {
            shell
                .page_view
                .as_ref()
                .map_or(0, |page| page.read(cx).drawn)
        })
    }
}

#[gpui_kit::test]
fn a_dialog_leaves_every_page_as_it_was_drawn(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    for route in [Route::Board, Route::Projects, Route::Accounts] {
        app.on(&main, |shell, window, cx| {
            shell.go(route.clone(), window, cx)
        });
        app.settle();
        app.frames(&main);
        let before = app.page_drawn(&main);
        app.on(&main, |shell, _, cx| {
            let bytes = vec![1];
            shell.lightbox = Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)));
            cx.notify();
        });
        let frames = app.frames(&main);
        assert!(frames >= 9, "{route:?}: {frames} frames");
        // When it opens, once more to keep it, and when the app listens to the service.
        let drawn = app.page_drawn(&main) - before;
        assert!(
            drawn <= 3,
            "{route:?}: drawn {drawn} times in {frames} frames"
        );
        app.on(&main, |shell, _, cx| {
            shell.lightbox = None;
            cx.notify();
        });
    }
}

#[gpui_kit::test]
fn another_page_appears_and_works_at_once(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Board, window, cx)
    });
    app.settle();
    app.frames(&main);
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Projects, window, cx)
    });
    assert!(app.on(&main, |shell, _, _| shell.veils.is_moving()));
    // Nothing waits for the end: another page can be asked for.
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Agents, window, cx)
    });
    app.frames(&main);
    app.on(&main, |shell, window, cx| {
        assert_eq!(shell.route, Route::Agents);
        assert!(!shell.veils.is_moving());
        shell.go(Route::Agents, window, cx);
    });
    assert!(!app.moves(&main), "the same page again");
}

#[gpui_kit::test]
fn a_page_of_the_configuration_fades_and_is_kept_meanwhile(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Agents, window, cx)
    });
    app.rest(&main);
    let before = app.page_drawn(&main);
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Accounts, window, cx)
    });
    assert!(app.moves(&main));
    let frames = app.frames(&main);
    let drawn = app.page_drawn(&main) - before;
    assert!(frames >= 7, "{frames} frames");
    assert!(drawn <= 4, "drawn {drawn} times in {frames} frames");
    // What is read again changes nothing.
    app.rest(&main);
    app.on(&main, |_, _, cx| cx.notify());
    assert!(!app.moves(&main));
}

#[gpui_kit::test]
fn a_tab_of_a_task_fades_and_is_kept_meanwhile(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let task = app.open(BIG_TASK);
    assert!(!app.moves(&task), "nothing moves when the window opens");
    app.rest(&task);
    let file = Tab::File {
        place: "w-lot-6".into(),
        path: "src/sessions/loader.ts".into(),
    };
    for (tab, fades) in [
        (file.clone(), true),
        (file, false),
        (Tab::Home, true),
        (Tab::Home, false),
    ] {
        let before = app.page_drawn(&task);
        app.on(&task, |shell, _, cx| {
            crate::screens::thread::open_tab(shell, tab.clone(), cx)
        });
        assert_eq!(app.moves(&task), fades, "{tab:?}");
        let frames = app.frames(&task);
        let drawn = app.page_drawn(&task) - before;
        assert!(
            drawn <= 4,
            "{tab:?}: drawn {drawn} times in {frames} frames"
        );
        app.rest(&task);
    }
}

#[gpui_kit::test]
fn a_drawer_that_the_page_draws_stays_open_under_a_picture(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.cx
        .simulate_window_resize(main.0, size(px(600.), px(700.)));
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Chats, window, cx)
    });
    app.settle();
    app.on(&main, |shell, _, cx| {
        shell.chats.pretend_drawer();
        cx.notify();
    });
    app.frames(&main);
    app.on(&main, |shell, _, cx| {
        let picture = Image::from_bytes(ImageFormat::Png, vec![1]);
        shell.lightbox = Some(Arc::new(picture));
        cx.notify();
    });
    // The picture moves, and the page would be kept if it drew no layer.
    for _ in 0..4 {
        app.cx.executor().advance_clock(Duration::from_millis(15));
        let asked = app.on(&main, |_, window, cx| window.simulate_next_frame(cx));
        assert!(asked > 0, "the picture moves over the drawer");
        app.on(&main, |shell, window, cx| {
            let page = shell.page_view.as_ref().expect("the page").entity_id();
            assert!(honeypot_ui::layers::come_from(page, window, cx));
        });
    }
}

#[gpui_kit::test]
fn a_tooltip_leaves_the_page_as_it_was_drawn(cx: &mut TestAppContext) {
    let mut app = Played::new(cx);
    let main = app.main();
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Board, window, cx)
    });
    app.rest(&main);
    // Along the top bar, until the pointer rests on something that has a tooltip.
    let found = (0..90).any(|step| {
        let position = point(px(1350. - 15. * step as f32), px(24.));
        app.on(&main, |_, window, cx| {
            let moved = MouseMoveEvent {
                position,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseMove(moved), cx)
        });
        app.cx.executor().advance_clock(Duration::from_millis(500));
        app.cx.run_until_parked();
        app.on(&main, |_, window, cx| {
            honeypot_ui::motion::tip_is_moving(window, cx)
        })
    });
    assert!(found, "no tooltip in the top bar");
    let before = app.page_drawn(&main);
    let frames = app.frames(&main);
    assert!(frames >= 9, "{frames} frames");
    let drawn = app.page_drawn(&main) - before;
    assert!(drawn <= 3, "drawn {drawn} times in {frames} frames");
}
