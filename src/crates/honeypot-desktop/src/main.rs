//! HoneyPot desktop app (GPUI). A thin layer: every screen asks a `ServiceClient` for data and
//! sends the user's decisions back. See README.md.
//!
//! ```text
//! honeypot-desktop [--mock] [--url http://127.0.0.1:7420] [--token <token>] [--lang fr|en] [--screen <name>]
//!                  [--task <id> [--execution <id>]]
//! ```

mod app;
mod client;
mod components;
mod editor;
mod fonts;
mod i18n;
mod images;
mod logo;
mod notify;
mod opener;
mod screens;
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

/// What the windows need to build a shell. Lives as long as the process (the tray keeps it alive).
#[derive(Clone)]
struct Config {
    client: Arc<dyn ServiceClient>,
    route: Route,
    /// The task opened at start (`--task`), and one of its older executions (`--execution`).
    task: Option<(honeypot_core::TaskId, Option<honeypot_core::ExecutionId>)>,
}

impl Global for Config {}

#[derive(Default)]
struct Args {
    mock: bool,
    url: Option<String>,
    token: Option<String>,
    lang: Option<String>,
    screen: Option<String>,
    task: Option<String>,
    execution: Option<String>,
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
            "--task" => args.task = it.next(),
            "--execution" => args.execution = it.next(),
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
            let mut shell = Shell::new(config.client.clone(), config.route.clone(), window, cx);
            if let Some((task, execution)) = &config.task {
                shell.open_task(task, window, cx);
                if execution.is_some() {
                    shell.cockpit.life.viewing = execution.clone();
                    shell.cockpit.reload(&mut shell.store);
                }
            }
            shell
        })
    });
    if let Err(error) = opened {
        eprintln!("honeypot-desktop: cannot open the window: {error}");
    }
    cx.activate(true);
}

/// The tray icon: the HoneyPot logo, decoded from the embedded 32 px PNG.
fn tray_icon_image() -> Icon {
    let rgba = image::load_from_memory_with_format(logo::PNG_32, image::ImageFormat::Png)
        .expect("the embedded logo is a valid PNG")
        .into_rgba8();
    let (w, h) = rgba.dimensions();
    Icon::from_rgba(rgba.into_raw(), w, h).expect("valid icon buffer")
}

fn main() {
    let args = parse_args();
    honeypot_i18n::init_from_env();
    if let Some(lang) = &args.lang {
        honeypot_i18n::set_locale(lang);
    }
    let client: Arc<dyn ServiceClient> = if args.mock {
        // Some screens need a demo in a given state (the empty inbox, a review without verdict).
        let mock = MockClient::new();
        Arc::new(match args.screen.as_deref() {
            Some("inbox-empty") => mock.without_decisions(),
            Some("review-bare") => mock.without_verdict(),
            _ => mock,
        })
    } else {
        // Same discovery as the CLI; a missing service or token shows in the app's banner.
        let address = ServiceAddress::discover(args.url.clone(), args.token.clone());
        eprintln!("honeypot-desktop: service {}", address.base_url);
        Arc::new(CachedClient::new(Arc::new(HttpClient::new(address))))
    };
    // OS toasts for new inbox items and ended executions; independent of the window.
    notify::spawn(client.clone(), notify::OsNotifier);
    let route = args
        .screen
        .as_deref()
        .and_then(Route::from_name)
        .unwrap_or(Route::Cockpit);
    let task = args.task.as_deref().map(|task| {
        (
            honeypot_core::TaskId::from(task),
            args.execution
                .as_deref()
                .map(honeypot_core::ExecutionId::from),
        )
    });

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
                task,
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
