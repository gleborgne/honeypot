//! What appears over a page, and the page itself, do not make the page again at each step.

// `gpui_kit::*` has a `test` of its own.
use core::prelude::v1::test;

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
    assert!(app.on(&main, |shell, _, _| shell.veil.is_moving()));
    // Nothing waits for the end: another page can be asked for.
    app.on(&main, |shell, window, cx| {
        shell.go(Route::Agents, window, cx)
    });
    app.frames(&main);
    app.on(&main, |shell, window, cx| {
        assert_eq!(shell.route, Route::Agents);
        assert!(!shell.veil.is_moving());
        // Beside the same list: nothing moves.
        shell.go(Route::Accounts, window, cx);
    });
    assert!(!app.on(&main, |shell, _, _| shell.veil.is_moving()));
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
