#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod controller;
mod prefs;
mod single_instance;
mod tray_icons;

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use lhmc_core::log_store::{init_tracing, LogStore};
use serde::Deserialize;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Theme, WindowBuilder};
use tracing::{info, warn};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use wry::http::{header, Request, Response, StatusCode};
use wry::{WebContext, WebViewBuilder};

use crate::controller::{resolve_workdir_and_config, AppEvent, ServerController, TaoDispatcher};
use crate::prefs::AppPrefs;
#[cfg(target_os = "windows")]
use crate::single_instance::bring_hwnd_to_front;
use crate::single_instance::{
    acquire_or_notify_existing, signal_quit_existing, AcquireOutcome,
};
use crate::tray_icons::{load_window_icon, TrayIconSet, TrayStatus, ICON_192_PNG, LOGO_MARK_PNG};

const INDEX_HTML: &str = include_str!("../ui/index.html");

#[derive(Debug, Parser)]
#[command(
    name = "lhmc-server",
    version,
    about = "LHMC – Local Host Media Centre Server Tray & Kontrollzentrum"
)]
struct Args {
    /// Working directory containing lhmc*.toml and data/
    #[arg(long)]
    workdir: Option<PathBuf>,

    /// Path to TOML configuration file
    #[arg(short, long)]
    config: Option<PathBuf>,

    /// Start minimized in the System Tray without showing the window
    #[arg(long)]
    minimized: bool,

    /// Signal an already running LHMC Server instance to quit cleanly and exit
    #[arg(long)]
    quit: bool,

    /// Do not auto-start the media server immediately on app launch
    #[arg(long)]
    no_autostart_server: bool,

    /// Legacy compatibility flag (ignored, server app does not auto-open browser)
    #[arg(long, hide = true)]
    no_browser: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum IpcAction {
    Ready,
    StartServer,
    StopServer,
    RestartServer,
    ScanAll,
    ScanSource {
        source_id: String,
    },
    ReparseLibrary,
    StopHls {
        session_id: String,
    },
    OpenWeb,
    OpenUrl {
        url: String,
    },
    OpenPath {
        target: String,
    },
    CopyText {
        text: String,
        #[serde(default = "default_copy_msg")]
        toast: String,
    },
    SetAutostart {
        enabled: bool,
    },
    SetPrefs {
        theme: Option<String>,
        minimize_to_tray_on_close: Option<bool>,
        start_minimized: Option<bool>,
        log_level_filter: Option<String>,
    },
    GetLogs {
        after_id: Option<u64>,
        level: Option<String>,
        query: Option<String>,
    },
    ClearLogs,
    CopyLogs {
        level: Option<String>,
        query: Option<String>,
    },
    HideToTray,
    QuitApp,
}

fn default_copy_msg() -> String {
    "In Zwischenablage kopiert.".to_string()
}

fn webview_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("LHMC-Server").join("webview");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("lhmc-server/webview");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".local/share/lhmc-server/webview");
        }
    }
    PathBuf::from("./data/server-webview")
}

fn handle_custom_protocol(req: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = req.uri().path();
    let (status, mime, bytes): (StatusCode, &'static str, Cow<'static, [u8]>) = match path {
        "/" | "/index.html" | "" => (
            StatusCode::OK,
            "text/html; charset=utf-8",
            Cow::Borrowed(INDEX_HTML.as_bytes()),
        ),
        "/logo-mark.png" => (StatusCode::OK, "image/png", Cow::Borrowed(LOGO_MARK_PNG)),
        "/icon-192.png" => (StatusCode::OK, "image/png", Cow::Borrowed(ICON_192_PNG)),
        _ => (
            StatusCode::NOT_FOUND,
            "text/plain; charset=utf-8",
            Cow::Borrowed(b"Not found"),
        ),
    };

    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "no-store")
        .body(bytes)
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"")))
}

struct TrayMenuHandles {
    status: MenuItem,
    toggle_window: MenuItem,
    scan: MenuItem,
    restart: MenuItem,
    start_stop: MenuItem,
    autostart: CheckMenuItem,
    toggle_window_id: MenuId,
    open_web_id: MenuId,
    scan_id: MenuId,
    restart_id: MenuId,
    start_stop_id: MenuId,
    autostart_id: MenuId,
    quit_id: MenuId,
}

struct TraySyncCache {
    status: Option<TrayStatus>,
    tooltip: String,
    status_label: String,
}

fn sync_tray(
    controller: &ServerController,
    icon_set: &TrayIconSet,
    handles: &TrayMenuHandles,
    tray: &Option<tray_icon::TrayIcon>,
    cache: &mut TraySyncCache,
    vis: bool,
) {
    let sum = controller.tray_summary();
    if cache.status != Some(sum.status) {
        if let Some(ref t) = tray {
            let _ = t.set_icon(Some(icon_set.for_status(sum.status)));
        }
        cache.status = Some(sum.status);
    }
    if cache.tooltip != sum.tooltip {
        if let Some(ref t) = tray {
            let _ = t.set_tooltip(Some(&sum.tooltip));
        }
        cache.tooltip = sum.tooltip;
    }
    if cache.status_label != sum.status_label {
        handles.status.set_text(&sum.status_label);
        cache.status_label = sum.status_label;
    }
    handles.toggle_window.set_text(if vis {
        "Fenster in Tray ausblenden"
    } else {
        "Server-Fenster öffnen"
    });
    handles.start_stop.set_text(if sum.is_running {
        "Server stoppen"
    } else {
        "Server starten"
    });
    handles.start_stop.set_enabled(!sum.is_busy);
    handles.scan.set_enabled(sum.is_running && !sum.is_busy);
    handles.restart.set_enabled(!sum.is_busy);
    handles.autostart.set_checked(sum.autostart_enabled);
}

fn push_ui_snapshot(controller: &ServerController, wv: &wry::WebView) {
    let snap = controller.build_snapshot();
    if let Ok(json) = serde_json::to_string(&snap) {
        let js = format!("window.__lhmcUpdate && window.__lhmcUpdate({json});");
        let _ = wv.evaluate_script(&js);
    }
}

fn push_new_logs(controller: &ServerController, wv: &wry::WebView, last_id: &mut u64) {
    let res = controller.query_logs(Some(*last_id), None, None, 250);
    if res.latest_id > *last_id || !res.entries.is_empty() {
        *last_id = res.latest_id;
        if let Ok(json) = serde_json::to_string(&res) {
            let js = format!("window.__lhmcAppendLogs && window.__lhmcAppendLogs({json});");
            let _ = wv.evaluate_script(&js);
        }
    }
}

fn show_and_focus_window(win: &tao::window::Window, vis: &mut bool) {
    win.set_minimized(false);
    win.set_visible(true);
    win.set_focus();
    #[cfg(target_os = "windows")]
    {
        use tao::platform::windows::WindowExtWindows;
        bring_hwnd_to_front(win.hwnd());
    }
    win.request_redraw();
    *vis = true;
}

fn main() -> Result<()> {
    let args = Args::parse();

    if args.quit {
        let _ = signal_quit_existing();
        return Ok(());
    }

    let instance_guard = match acquire_or_notify_existing() {
        AcquireOutcome::Primary(g) => g,
        AcquireOutcome::AlreadyRunningSignaled => return Ok(()),
    };

    let (workdir, config_path) = resolve_workdir_and_config(args.workdir, args.config);
    let log_file = workdir.join("data").join("logs").join("lhmc-server.log");
    let log_store = LogStore::new(Some(log_file));
    init_tracing(Arc::clone(&log_store), cfg!(debug_assertions));

    // If OS autostart is enabled and the app folder was moved, self-heal the registered path
    if !cfg!(debug_assertions) {
        if let Ok(true) = autostart::sync_if_enabled(&workdir, &config_path) {
            info!("Autostart-Pfad automatisch auf aktuellen Ordner aktualisiert");
        }
    }

    let prefs = AppPrefs::load(&workdir);
    let start_minimized = args.minimized || prefs.start_minimized;

    info!(
        version = env!("CARGO_PKG_VERSION"),
        workdir = %workdir.display(),
        config = %config_path.display(),
        start_minimized,
        "LHMC Server Kontrollzentrum gestartet"
    );

    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    {
        let p_show = proxy.clone();
        let p_quit = proxy.clone();
        instance_guard.spawn_listeners(
            move || {
                let _ = p_show.send_event(AppEvent::ShowWindow);
            },
            move || {
                let _ = p_quit.send_event(AppEvent::Quit);
            },
        );
    }

    {
        let p_tray = proxy.clone();
        TrayIconEvent::set_event_handler(Some(move |ev| {
            let _ = p_tray.send_event(AppEvent::Tray(ev));
        }));
        let p_menu = proxy.clone();
        MenuEvent::set_event_handler(Some(move |ev| {
            let _ = p_menu.send_event(AppEvent::Menu(ev));
        }));
    }

    let dispatcher = Arc::new(TaoDispatcher(proxy.clone()));
    let controller = ServerController::new(log_store, workdir, config_path, prefs.clone(), dispatcher)?;

    let icon_set = TrayIconSet::load()?;
    let menu_status = MenuItem::new("● LHMC Server · Startet...", false, None);
    let menu_toggle_window = MenuItem::new(
        if start_minimized {
            "Server-Fenster öffnen"
        } else {
            "Fenster in Tray ausblenden"
        },
        true,
        None,
    );
    let menu_open_web = MenuItem::new("Web-App im Browser öffnen", true, None);
    let menu_scan = MenuItem::new("Bibliothek jetzt scannen", true, None);
    let menu_restart = MenuItem::new("Server neu starten", true, None);
    let menu_start_stop = MenuItem::new("Server stoppen", true, None);
    let menu_autostart = CheckMenuItem::new(
        "Mit Windows starten",
        true,
        autostart::is_enabled(),
        None,
    );
    let menu_quit = MenuItem::new("LHMC Server komplett beenden", true, None);

    let tray_menu = Menu::new();
    tray_menu.append(&menu_status)?;
    tray_menu.append(&menu_toggle_window)?;
    tray_menu.append(&menu_open_web)?;
    tray_menu.append(&PredefinedMenuItem::separator())?;
    tray_menu.append(&menu_scan)?;
    tray_menu.append(&menu_restart)?;
    tray_menu.append(&menu_start_stop)?;
    tray_menu.append(&PredefinedMenuItem::separator())?;
    tray_menu.append(&menu_autostart)?;
    tray_menu.append(&PredefinedMenuItem::separator())?;
    tray_menu.append(&menu_quit)?;

    let tray_handles = TrayMenuHandles {
        toggle_window_id: menu_toggle_window.id().clone(),
        open_web_id: menu_open_web.id().clone(),
        scan_id: menu_scan.id().clone(),
        restart_id: menu_restart.id().clone(),
        start_stop_id: menu_start_stop.id().clone(),
        autostart_id: menu_autostart.id().clone(),
        quit_id: menu_quit.id().clone(),
        status: menu_status,
        toggle_window: menu_toggle_window,
        scan: menu_scan,
        restart: menu_restart,
        start_stop: menu_start_stop,
        autostart: menu_autostart,
    };

    let mut tray_icon = Some(
        TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu))
            .with_menu_on_left_click(false)
            .with_tooltip("LHMC Server – Startet...")
            .with_icon(icon_set.for_status(TrayStatus::Busy))
            .build()?,
    );

    let mut win_builder = WindowBuilder::new()
        .with_title("LHMC Server")
        .with_inner_size(LogicalSize::new(1160.0, 770.0))
        .with_min_inner_size(LogicalSize::new(860.0, 580.0))
        .with_visible(!start_minimized)
        .with_theme(Some(if prefs.theme == "light" {
            Theme::Light
        } else {
            Theme::Dark
        }));

    if let Some(win_icon) = load_window_icon() {
        win_builder = win_builder.with_window_icon(Some(win_icon));
    }
    let window = win_builder.build(&event_loop)?;

    let wv_dir = webview_data_dir();
    let _ = std::fs::create_dir_all(&wv_dir);
    let mut web_context = WebContext::new(Some(wv_dir));

    let bg = if prefs.theme == "light" {
        (244, 246, 251, 255)
    } else {
        (7, 9, 14, 255)
    };

    let ipc_proxy = proxy.clone();
    #[cfg(target_os = "windows")]
    let app_url = "http://lhmcapp.localhost/";
    #[cfg(not(target_os = "windows"))]
    let app_url = "lhmcapp://localhost/";

    let wv_builder = WebViewBuilder::with_web_context(&mut web_context)
        .with_background_color(bg)
        .with_custom_protocol("lhmcapp".into(), move |_id, req| handle_custom_protocol(req))
        .with_url(app_url)
        .with_ipc_handler(move |req| {
            let _ = ipc_proxy.send_event(AppEvent::Ipc(req.body().to_string()));
        });

    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix;
        use wry::WebViewBuilderExtUnix;
        let vbox = window.default_vbox().expect("GTK default vbox");
        wv_builder.build_gtk(vbox)?
    };
    #[cfg(not(target_os = "linux"))]
    let webview = wv_builder.build(&window)?;

    // Start the media server immediately in background (non-blocking)
    if !args.no_autostart_server {
        controller.start_server_async();
    }

    // 1-second timer wakes the loop cleanly; when minimized it only checks lightweight status
    {
        let tick_proxy = proxy.clone();
        std::thread::Builder::new()
            .name("lhmc-ui-tick".into())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                if tick_proxy.send_event(AppEvent::Tick).is_err() {
                    break;
                }
            })
            .ok();
    }

    let mut window_visible = !start_minimized;
    let mut ui_ready = false;
    let mut quitting = false;
    let mut tray_cache = TraySyncCache {
        status: None,
        tooltip: String::new(),
        status_label: String::new(),
    };
    let mut last_log_id_pushed: u64 = 0;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if controller.prefs().minimize_to_tray_on_close {
                    window.set_visible(false);
                    window_visible = false;
                    sync_tray(
                        &controller,
                        &icon_set,
                        &tray_handles,
                        &tray_icon,
                        &mut tray_cache,
                        window_visible,
                    );
                } else if !quitting {
                    quitting = true;
                    controller.shutdown_for_exit();
                }
            }

            Event::UserEvent(AppEvent::ShowWindow) => {
                show_and_focus_window(&window, &mut window_visible);
                sync_tray(
                    &controller,
                    &icon_set,
                    &tray_handles,
                    &tray_icon,
                    &mut tray_cache,
                    window_visible,
                );
                if ui_ready {
                    push_ui_snapshot(&controller, &webview);
                    push_new_logs(&controller, &webview, &mut last_log_id_pushed);
                }
            }

            Event::UserEvent(AppEvent::StateChanged) | Event::UserEvent(AppEvent::Tick) => {
                sync_tray(
                    &controller,
                    &icon_set,
                    &tray_handles,
                    &tray_icon,
                    &mut tray_cache,
                    window_visible,
                );
                if window_visible && ui_ready {
                    push_ui_snapshot(&controller, &webview);
                    push_new_logs(&controller, &webview, &mut last_log_id_pushed);
                }
            }

            Event::UserEvent(AppEvent::Toast { kind, message }) => {
                if window_visible && ui_ready {
                    if let Ok(payload) = serde_json::to_string(&serde_json::json!({
                        "kind": kind,
                        "message": message,
                    })) {
                        let _ = webview.evaluate_script(&format!(
                            "window.__lhmcToast && window.__lhmcToast({payload});"
                        ));
                    }
                }
            }

            Event::UserEvent(AppEvent::LogData(json)) => {
                if ui_ready {
                    let _ = webview.evaluate_script(&format!(
                        "window.__lhmcSetLogs && window.__lhmcSetLogs({json});"
                    ));
                }
            }

            Event::UserEvent(AppEvent::Tray(
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                },
            )) => {
                show_and_focus_window(&window, &mut window_visible);
                sync_tray(
                    &controller,
                    &icon_set,
                    &tray_handles,
                    &tray_icon,
                    &mut tray_cache,
                    window_visible,
                );
                if ui_ready {
                    push_ui_snapshot(&controller, &webview);
                    push_new_logs(&controller, &webview, &mut last_log_id_pushed);
                }
            }

            Event::UserEvent(AppEvent::Menu(menu_ev)) => {
                let id = menu_ev.id();
                if id == &tray_handles.toggle_window_id {
                    if window_visible {
                        window.set_visible(false);
                        window_visible = false;
                    } else {
                        show_and_focus_window(&window, &mut window_visible);
                        if ui_ready {
                            push_ui_snapshot(&controller, &webview);
                            push_new_logs(&controller, &webview, &mut last_log_id_pushed);
                        }
                    }
                    sync_tray(
                        &controller,
                        &icon_set,
                        &tray_handles,
                        &tray_icon,
                        &mut tray_cache,
                        window_visible,
                    );
                } else if id == &tray_handles.open_web_id {
                    controller.open_web_ui();
                } else if id == &tray_handles.scan_id {
                    controller.trigger_scan_all();
                } else if id == &tray_handles.restart_id {
                    controller.restart_server_async();
                } else if id == &tray_handles.start_stop_id {
                    if controller.running_server().is_some() {
                        controller.stop_server_async();
                    } else {
                        controller.start_server_async();
                    }
                } else if id == &tray_handles.autostart_id {
                    let target = tray_handles.autostart.is_checked();
                    controller.toggle_autostart(target);
                } else if id == &tray_handles.quit_id && !quitting {
                    quitting = true;
                    controller.shutdown_for_exit();
                }
            }

            Event::UserEvent(AppEvent::Ipc(raw)) => {
                match serde_json::from_str::<IpcAction>(&raw) {
                    Ok(IpcAction::Ready) => {
                        ui_ready = true;
                        push_ui_snapshot(&controller, &webview);
                        let initial_logs = controller.query_logs(None, None, None, 1500);
                        last_log_id_pushed = initial_logs.latest_id;
                        if let Ok(json) = serde_json::to_string(&initial_logs) {
                            let _ = webview.evaluate_script(&format!(
                                "window.__lhmcSetLogs && window.__lhmcSetLogs({json});"
                            ));
                        }
                    }
                    Ok(IpcAction::StartServer) => controller.start_server_async(),
                    Ok(IpcAction::StopServer) => controller.stop_server_async(),
                    Ok(IpcAction::RestartServer) => controller.restart_server_async(),
                    Ok(IpcAction::ScanAll) => controller.trigger_scan_all(),
                    Ok(IpcAction::ScanSource { source_id }) => {
                        controller.trigger_scan_source(source_id)
                    }
                    Ok(IpcAction::ReparseLibrary) => controller.trigger_reparse_library(),
                    Ok(IpcAction::StopHls { session_id }) => {
                        controller.stop_hls_session(session_id)
                    }
                    Ok(IpcAction::OpenWeb) => controller.open_web_ui(),
                    Ok(IpcAction::OpenUrl { url }) => controller.open_url(&url),
                    Ok(IpcAction::OpenPath { target }) => controller.open_target_path(&target),
                    Ok(IpcAction::CopyText { text, toast }) => {
                        controller.copy_to_clipboard(&text, &toast)
                    }
                    Ok(IpcAction::SetAutostart { enabled }) => controller.toggle_autostart(enabled),
                    Ok(IpcAction::SetPrefs {
                        theme,
                        minimize_to_tray_on_close,
                        start_minimized,
                        log_level_filter,
                    }) => {
                        if let Some(ref t) = theme {
                            window.set_theme(Some(if t == "light" {
                                Theme::Light
                            } else {
                                Theme::Dark
                            }));
                        }
                        controller.update_prefs(
                            theme,
                            minimize_to_tray_on_close,
                            start_minimized,
                            log_level_filter,
                        );
                    }
                    Ok(IpcAction::GetLogs {
                        after_id,
                        level,
                        query,
                    }) => {
                        let res = controller.query_logs(
                            after_id,
                            level.as_deref(),
                            query.as_deref(),
                            1500,
                        );
                        last_log_id_pushed = last_log_id_pushed.max(res.latest_id);
                        if let Ok(json) = serde_json::to_string(&res) {
                            let _ = proxy.send_event(AppEvent::LogData(json));
                        }
                    }
                    Ok(IpcAction::ClearLogs) => {
                        controller.clear_logs();
                        let empty = controller.query_logs(None, None, None, 1500);
                        last_log_id_pushed = empty.latest_id;
                        if let Ok(json) = serde_json::to_string(&empty) {
                            let _ = proxy.send_event(AppEvent::LogData(json));
                        }
                    }
                    Ok(IpcAction::CopyLogs { level, query }) => {
                        controller.copy_filtered_logs(level.as_deref(), query.as_deref());
                    }
                    Ok(IpcAction::HideToTray) => {
                        window.set_visible(false);
                        window_visible = false;
                        sync_tray(
                            &controller,
                            &icon_set,
                            &tray_handles,
                            &tray_icon,
                            &mut tray_cache,
                            window_visible,
                        );
                    }
                    Ok(IpcAction::QuitApp) => {
                        if !quitting {
                            quitting = true;
                            controller.shutdown_for_exit();
                        }
                    }
                    Err(e) => {
                        warn!(error = %e, raw = %raw, "Unbekannte IPC-Nachricht von Server-UI");
                    }
                }
            }

            Event::UserEvent(AppEvent::Quit) => {
                if !quitting {
                    quitting = true;
                    controller.shutdown_for_exit();
                }
            }

            Event::UserEvent(AppEvent::ExitNow) => {
                // Explicitly drop TrayIcon before exiting so no ghost icon lingers in the taskbar
                tray_icon.take();
                *control_flow = ControlFlow::Exit;
            }

            _ => {}
        }

        let _ = &instance_guard;
    });
}
