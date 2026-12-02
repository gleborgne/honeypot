//! HoneyPot desktop app (GPUI). A thin layer: every screen asks a `ServiceClient` for data and
//! sends the user's decisions back. See README.md.
//!
//! ```text
//! honeypot-desktop [--mock] [--url http://127.0.0.1:7420] [--token <token>] [--lang fr|en] [--screen <name>]
//! ```
//!
//! Without `--mock`, the app connects to the local service, or starts it (`service_process.rs`).
//! With `--mock`, `--screen` also takes `onboarding`, `connection-failed` and `onboarding-done`
//! to show the start-up screens.

mod app;
mod client;
mod components;
mod editor;
mod fonts;
mod i18n;
mod images;
mod notify;
mod screens;
mod service_process;
mod setup;
mod store;
mod theme;
mod viewmodel;

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

use app::{Route, Shell};
use client::ServiceClient;
use client::cache::CachedClient;
use client::http::{HttpClient, ServiceAddress};
use client::mock::MockClient;
use i18n::tr;
use service_process::{Failure, ServiceState, Supervisor};

/// What the windows need to build a shell. Lives as long as the process (the tray keeps it alive).
#[derive(Clone)]
struct Config {
    client: Arc<dyn ServiceClient>,
    route: Route,
    service: Supervisor,
    /// Show the "ready" panel of the end of the onboarding (`--screen onboarding-done`).
    ready: bool,
}

impl Global for Config {}

#[derive(Default)]
struct Args {
    mock: bool,
    url: Option<String>,
    token: Option<String>,
    lang: Option<String>,
    screen: Option<String>,
}

fn parse_args() -> Args {
    let mut args = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--mock" => args.mock = true,
            "--url" => args.url = it.next(),
            "--token" => args.token = it.next(),
            "--lang" => args.lang = it.next(),
            "--screen" => args.screen = it.next(),
            other => eprintln!("honeypot-desktop: ignoring unknown argument `{other}`"),
        }
    }
    args
}

/// Opens the main window, or brings it to the front if it already exists.
fn show_window(cx: &mut App) {
    if let Some(handle) = cx.windows().into_iter().next() {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let config = cx.global::<Config>().clone();
    let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some("HoneyPot".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(
                config.client.clone(),
                config.route.clone(),
                config.service.clone(),
                window,
                cx,
            );
            shell.startup.ready = config.ready;
            shell
        })
    });
    if let Err(error) = opened {
        eprintln!("honeypot-desktop: cannot open the window: {error}");
    }
    cx.activate(true);
}

/// A 32x32 amber disc with a dark ring, generated at runtime (no asset needed).
fn tray_icon_image() -> Icon {
    let (w, h) = (32u32, 32u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let d = (dx * dx + dy * dy).sqrt();
            let px = if d < 12.0 {
                [0xE9, 0xA4, 0x22, 0xFF]
            } else if d < 14.0 {
                [0x1C, 0x1B, 0x19, 0xFF]
            } else {
                [0, 0, 0, 0]
            };
            rgba.extend_from_slice(&px);
        }
    }
    Icon::from_rgba(rgba, w, h).expect("valid icon buffer")
}

/// The service state shown by the mock for a start-up `--screen`.
fn mock_service(screen: Option<&str>) -> (ServiceState, bool) {
    match screen {
        Some("onboarding") => (ServiceState::NeedsRoot, false),
        Some("connection-failed") => (
            ServiceState::Failed(Failure::Exited(
                "address 127.0.0.1:7420 already in use (os error 10048)".into(),
            )),
            false,
        ),
        Some("onboarding-done") => (ServiceState::Running { managed: true }, true),
        _ => (ServiceState::Running { managed: false }, false),
    }
}

/// The language: `--lang`, else the machine settings, else `HONEYPOT_LANG` and the system.
fn init_language(lang: Option<&str>) {
    honeypot_i18n::init_from_env();
    let saved = || {
        service_process::data_layout()
            .and_then(|layout| honeypot_store::MachineSettings::load(&layout).ok())
            .and_then(|settings| settings.language)
    };
    if let Some(lang) = lang.map(str::to_owned).or_else(saved) {
        honeypot_i18n::set_locale(&lang);
    }
}

fn main() {
    let args = parse_args();
    init_language(args.lang.as_deref());
    let (client, service, ready): (Arc<dyn ServiceClient>, Supervisor, bool) = if args.mock {
        let (state, ready) = mock_service(args.screen.as_deref());
        (Arc::new(MockClient::new()), Supervisor::fixed(state), ready)
    } else {
        // Same discovery as the CLI. The supervisor connects to a running service or starts one.
        let address = ServiceAddress::discover(args.url.clone(), args.token.clone());
        eprintln!("honeypot-desktop: service {}", address.base_url);
        let service = Supervisor::new(address.clone(), service_process::data_layout());
        service.start();
        let client = Arc::new(CachedClient::new(Arc::new(HttpClient::new(address))));
        (client, service, false)
    };
    // OS toasts for new inbox items and ended executions; independent of the window.
    notify::spawn(client.clone(), notify::OsNotifier);
    let route = args
        .screen
        .as_deref()
        .and_then(Route::from_name)
        .unwrap_or(Route::Cockpit);
    let on_quit = service.clone();

    // Explicit quit: closing the last window must NOT end the process, the tray keeps it alive.
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            fonts::register(cx);
            cx.set_global(Config {
                client,
                route,
                service,
                ready,
            });

            // The tray icon belongs to this app (not to the service). Created on the main thread.
            let menu = Menu::new();
            let show_item = MenuItem::new(tr("ui.tray.show"), true, None);
            let quit_item = MenuItem::new(tr("ui.tray.quit"), true, None);
            menu.append_items(&[&show_item, &quit_item])
                .expect("tray menu");
            let tray = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip(tr("ui.tray.tooltip"))
                .with_icon(tray_icon_image())
                .build()
                .expect("tray icon");
            let (show_id, quit_id) = (show_item.id().clone(), quit_item.id().clone());

            // The tray-icon channels are polled; no event loop of its own on Windows.
            cx.spawn(async move |cx| {
                let _tray = tray; // keep the icon alive for the whole process
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    while let Ok(event) = MenuEvent::receiver().try_recv() {
                        if event.id == show_id {
                            cx.update(show_window);
                        } else if event.id == quit_id {
                            // The service the app started stops with it, cleanly.
                            on_quit.shutdown_managed();
                            cx.update(|cx| cx.quit());
                        }
                    }
                    while let Ok(event) = TrayIconEvent::receiver().try_recv() {
                        if matches!(event, TrayIconEvent::DoubleClick { .. }) {
                            cx.update(show_window);
                        }
                    }
                }
            })
            .detach();

            show_window(cx);
        });
}
