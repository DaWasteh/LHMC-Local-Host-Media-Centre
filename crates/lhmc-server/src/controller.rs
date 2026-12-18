use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use lhmc_core::config::{AppConfig, CliArgs};
use lhmc_core::log_store::{LogCounts, LogQueryResult, LogStore};
use lhmc_core::metrics::MetricsSnapshot;
use lhmc_core::server::{start_server, RunningServer};
use lhmc_db::{LibraryStats, StorageSource};
use lhmc_scanner::LiveSourceScanProgress;
use lhmc_transcode::{ActiveHlsSessionInfo, HardwareCapabilities};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Serialize;
use tokio::runtime::Runtime;
use tracing::{error, info, warn};

use crate::autostart::{self, clean_windows_path};
use crate::prefs::AppPrefs;
use crate::tray_icons::TrayStatus;

#[derive(Debug, Clone)]
pub enum AppEvent {
    Tick,
    StateChanged,
    ShowWindow,
    Quit,
    ExitNow,
    Ipc(String),
    Tray(tray_icon::TrayIconEvent),
    Menu(tray_icon::menu::MenuEvent),
    Toast { kind: String, message: String },
    LogData(String),
}

pub trait EventDispatcher: Send + Sync + 'static {
    fn dispatch(&self, ev: AppEvent);
}

#[derive(Clone)]
pub struct TaoDispatcher(pub tao::event_loop::EventLoopProxy<AppEvent>);

impl EventDispatcher for TaoDispatcher {
    fn dispatch(&self, ev: AppEvent) {
        let _ = self.0.send_event(ev);
    }
}

pub enum ServerSlot {
    Starting,
    Running(Arc<RunningServer>),
    Stopping,
    Stopped,
    Error(String),
}

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticsInfo {
    pub workdir: String,
    pub config_path: String,
    pub db_path: String,
    pub db_size_bytes: u64,
    pub cache_dir: String,
    pub log_file_path: String,
    pub log_file_size_bytes: u64,
    pub scan_on_startup: bool,
    pub watch_enabled: bool,
    pub ffprobe_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AutostartInfo {
    pub enabled: bool,
    pub command: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DashboardSnapshot {
    pub version: &'static str,
    pub server_state: &'static str,
    pub server_error: Option<String>,
    pub server_name: String,
    pub server_id: Option<String>,
    pub uptime_secs: u64,
    pub bind_addr: Option<String>,
    pub port: u16,
    pub mdns_active: bool,
    pub mdns_service_type: String,
    pub local_url: String,
    pub primary_lan_url: Option<String>,
    pub lan_urls: Vec<String>,
    pub pairing_uri: Option<String>,
    pub qr_svg: Option<String>,
    pub stats: Option<LibraryStats>,
    pub sources: Vec<StorageSource>,
    pub active_scans: Vec<LiveSourceScanProgress>,
    pub hardware: Option<HardwareCapabilities>,
    pub hls_sessions: Vec<ActiveHlsSessionInfo>,
    pub metrics: MetricsSnapshot,
    pub log_counts: LogCounts,
    pub diagnostics: DiagnosticsInfo,
    pub prefs: AppPrefs,
    pub autostart: AutostartInfo,
}

pub struct TraySummary {
    pub status: TrayStatus,
    pub status_label: String,
    pub tooltip: String,
    pub is_running: bool,
    pub is_busy: bool,
    pub autostart_enabled: bool,
    pub primary_url: String,
}

struct CachedLibraryData {
    stats: Option<LibraryStats>,
    sources: Vec<StorageSource>,
    refreshed_at: Option<Instant>,
}

pub struct ServerController {
    runtime: Runtime,
    log_store: Arc<LogStore>,
    workdir: PathBuf,
    config_path: PathBuf,
    prefs: Mutex<AppPrefs>,
    slot: RwLock<ServerSlot>,
    cached_lib: Mutex<CachedLibraryData>,
    cached_qr: Mutex<Option<(String, String)>>,
    lifecycle_busy: AtomicBool,
    dispatcher: Arc<dyn EventDispatcher>,
}

impl ServerController {
    pub fn new(
        log_store: Arc<LogStore>,
        workdir: PathBuf,
        config_path: PathBuf,
        prefs: AppPrefs,
        dispatcher: Arc<dyn EventDispatcher>,
    ) -> Result<Arc<Self>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("lhmc-tokio")
            .build()?;

        Ok(Arc::new(Self {
            runtime,
            log_store,
            workdir,
            config_path,
            prefs: Mutex::new(prefs),
            slot: RwLock::new(ServerSlot::Stopped),
            cached_lib: Mutex::new(CachedLibraryData {
                stats: None,
                sources: Vec::new(),
                refreshed_at: None,
            }),
            cached_qr: Mutex::new(None),
            lifecycle_busy: AtomicBool::new(false),
            dispatcher,
        }))
    }

    pub fn prefs(&self) -> AppPrefs {
        self.prefs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn start_server_async(self: &Arc<Self>) {
        if self.lifecycle_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        {
            let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
            if matches!(*guard, ServerSlot::Running(_) | ServerSlot::Starting) {
                self.lifecycle_busy.store(false, Ordering::Release);
                return;
            }
        }
        {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            *guard = ServerSlot::Starting;
        }
        self.dispatcher.dispatch(AppEvent::StateChanged);

        let ctrl = Arc::clone(self);
        self.runtime.spawn(async move {
            let result = ctrl.load_config_and_start().await;
            match result {
                Ok(running) => {
                    let arc = Arc::new(running);
                    {
                        let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                        *guard = ServerSlot::Running(arc);
                    }
                    ctrl.invalidate_lib_cache();
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                }
                Err(e) => {
                    let msg = e.to_string();
                    error!(error = %msg, "LHMC Server konnte nicht gestartet werden");
                    {
                        let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                        *guard = ServerSlot::Error(msg.clone());
                    }
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "error".into(),
                        message: msg,
                    });
                }
            }
            ctrl.lifecycle_busy.store(false, Ordering::Release);
        });
    }

    async fn load_config_and_start(&self) -> Result<RunningServer> {
        let cfg = self.load_app_config()?;
        start_server(cfg, self.config_path.clone()).await
    }

    fn load_app_config(&self) -> Result<AppConfig> {
        let cli = CliArgs {
            config: self.config_path.clone(),
            server_name: None,
            host: None,
            port: None,
            db: None,
            cache_dir: None,
            no_mdns: false,
            no_watch: false,
            no_startup_scan: false,
            ffprobe: false,
            add_sources: Vec::new(),
        };
        AppConfig::load(cli)
    }

    pub fn stop_server_async(self: &Arc<Self>) {
        if self.lifecycle_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            match &*guard {
                ServerSlot::Running(r) => {
                    let r_clone = Arc::clone(r);
                    *guard = ServerSlot::Stopping;
                    Some(r_clone)
                }
                _ => None,
            }
        };
        let Some(server) = running else {
            self.lifecycle_busy.store(false, Ordering::Release);
            return;
        };
        self.dispatcher.dispatch(AppEvent::StateChanged);

        let ctrl = Arc::clone(self);
        self.runtime.spawn(async move {
            server.shutdown().await;
            {
                let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                *guard = ServerSlot::Stopped;
            }
            ctrl.dispatcher.dispatch(AppEvent::StateChanged);
            ctrl.dispatcher.dispatch(AppEvent::Toast {
                kind: "info".into(),
                message: "LHMC Server wurde sauber gestoppt.".into(),
            });
            ctrl.lifecycle_busy.store(false, Ordering::Release);
        });
    }

    pub fn restart_server_async(self: &Arc<Self>) {
        if self.lifecycle_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let running = {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            let prev = match &*guard {
                ServerSlot::Running(r) => Some(Arc::clone(r)),
                _ => None,
            };
            *guard = ServerSlot::Stopping;
            prev
        };
        self.dispatcher.dispatch(AppEvent::StateChanged);

        let ctrl = Arc::clone(self);
        self.runtime.spawn(async move {
            if let Some(server) = running {
                server.shutdown().await;
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            {
                let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                *guard = ServerSlot::Starting;
            }
            ctrl.dispatcher.dispatch(AppEvent::StateChanged);

            match ctrl.load_config_and_start().await {
                Ok(new_server) => {
                    {
                        let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                        *guard = ServerSlot::Running(Arc::new(new_server));
                    }
                    ctrl.invalidate_lib_cache();
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "ok".into(),
                        message: "LHMC Server erfolgreich neu gestartet.".into(),
                    });
                }
                Err(e) => {
                    let msg = e.to_string();
                    error!(error = %msg, "Neustart fehlgeschlagen");
                    {
                        let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                        *guard = ServerSlot::Error(msg.clone());
                    }
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "error".into(),
                        message: msg,
                    });
                }
            }
            ctrl.lifecycle_busy.store(false, Ordering::Release);
        });
    }

    pub fn shutdown_for_exit(self: &Arc<Self>) {
        let running = {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            match &*guard {
                ServerSlot::Running(r) => {
                    let r_clone = Arc::clone(r);
                    *guard = ServerSlot::Stopping;
                    Some(r_clone)
                }
                _ => None,
            }
        };
        let ctrl = Arc::clone(self);
        std::thread::Builder::new()
            .name("lhmc-shutdown".into())
            .spawn(move || {
                if let Some(server) = running {
                    ctrl.runtime.block_on(server.shutdown());
                }
                {
                    let mut guard = ctrl.slot.write().unwrap_or_else(|e| e.into_inner());
                    *guard = ServerSlot::Stopped;
                }
                ctrl.dispatcher.dispatch(AppEvent::ExitNow);
            })
            .ok();
    }

    pub fn trigger_scan_all(self: &Arc<Self>) {
        let Some(server) = self.running_server() else {
            self.dispatcher.dispatch(AppEvent::Toast {
                kind: "warn".into(),
                message: "Server läuft nicht — Scan nicht möglich.".into(),
            });
            return;
        };
        let ctrl = Arc::clone(self);
        self.dispatcher.dispatch(AppEvent::Toast {
            kind: "info".into(),
            message: "Bibliotheks-Scan gestartet...".into(),
        });
        self.runtime.spawn(async move {
            let scanner = Arc::clone(&server.state().scanner);
            let watcher = server.state().watcher.clone();
            let res = tokio::task::spawn_blocking(move || scanner.scan_all_sources("manual")).await;
            match res {
                Ok(Ok(reports)) => {
                    if let Some(w) = watcher {
                        w.sync_watches().await;
                    }
                    info!(sources_scanned = reports.len(), "Manual scan from Server UI completed");
                    ctrl.invalidate_lib_cache();
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "ok".into(),
                        message: format!("Scan abgeschlossen ({} Quellen geprüft).", reports.len()),
                    });
                }
                Ok(Err(e)) => {
                    warn!(error = %e, "Manual scan failed");
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "error".into(),
                        message: format!("Scan-Fehler: {e}"),
                    });
                }
                Err(e) => {
                    warn!(error = %e, "Manual scan task error");
                }
            }
        });
    }

    pub fn trigger_scan_source(self: &Arc<Self>, source_id: String) {
        let Some(server) = self.running_server() else {
            return;
        };
        let ctrl = Arc::clone(self);
        self.dispatcher.dispatch(AppEvent::Toast {
            kind: "info".into(),
            message: "Quellen-Scan gestartet...".into(),
        });
        self.runtime.spawn(async move {
            let scanner = Arc::clone(&server.state().scanner);
            let watcher = server.state().watcher.clone();
            let sid = source_id.clone();
            let res = tokio::task::spawn_blocking(move || scanner.scan_source(&sid, "manual")).await;
            match res {
                Ok(Ok(rep)) => {
                    if let Some(w) = watcher {
                        w.sync_watches().await;
                    }
                    ctrl.invalidate_lib_cache();
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "ok".into(),
                        message: format!(
                            "{}: {} Dateien geprüft ({} neu).",
                            rep.source_name, rep.files_scanned, rep.files_added
                        ),
                    });
                }
                Ok(Err(e)) => {
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "error".into(),
                        message: format!("Quellen-Scan fehlgeschlagen: {e}"),
                    });
                }
                Err(_) => {}
            }
        });
    }

    pub fn trigger_reparse_library(self: &Arc<Self>) {
        let Some(server) = self.running_server() else {
            return;
        };
        let ctrl = Arc::clone(self);
        self.dispatcher.dispatch(AppEvent::Toast {
            kind: "info".into(),
            message: "Bibliothek wird neu geparst...".into(),
        });
        self.runtime.spawn(async move {
            let scanner = Arc::clone(&server.state().scanner);
            let res = tokio::task::spawn_blocking(move || scanner.reparse_video_library()).await;
            match res {
                Ok(Ok(rep)) => {
                    ctrl.invalidate_lib_cache();
                    ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "ok".into(),
                        message: format!(
                            "Neu-Parsing fertig ({} Dateien geprüft, {} neu gruppiert).",
                            rep.files_checked, rep.files_regrouped
                        ),
                    });
                }
                Ok(Err(e)) => {
                    ctrl.dispatcher.dispatch(AppEvent::Toast {
                        kind: "error".into(),
                        message: format!("Neu-Parsing fehlgeschlagen: {e}"),
                    });
                }
                Err(_) => {}
            }
        });
    }

    pub fn stop_hls_session(self: &Arc<Self>, session_id: String) {
        let Some(server) = self.running_server() else {
            return;
        };
        let ctrl = Arc::clone(self);
        self.runtime.spawn(async move {
            if server.state().transcoder.stop_session(&session_id).await {
                ctrl.dispatcher.dispatch(AppEvent::StateChanged);
                ctrl.dispatcher.dispatch(AppEvent::Toast {
                    kind: "info".into(),
                    message: "Transcoding-Session beendet.".into(),
                });
            }
        });
    }

    pub fn toggle_autostart(&self, enable: bool) {
        match autostart::set_enabled(enable, &self.workdir, &self.config_path) {
            Ok(()) => {
                info!(enabled = enable, "Windows-Autostart aktualisiert");
                self.dispatcher.dispatch(AppEvent::StateChanged);
                self.dispatcher.dispatch(AppEvent::Toast {
                    kind: "ok".into(),
                    message: if enable {
                        "Autostart aktiviert (startet minimiert im System-Tray).".into()
                    } else {
                        "Autostart deaktiviert.".into()
                    },
                });
            }
            Err(e) => {
                error!(error = %e, "Autostart-Einstellung fehlgeschlagen");
                self.dispatcher.dispatch(AppEvent::StateChanged);
                self.dispatcher.dispatch(AppEvent::Toast {
                    kind: "error".into(),
                    message: format!("Autostart-Fehler: {e}"),
                });
            }
        }
    }

    pub fn update_prefs(
        &self,
        theme: Option<String>,
        minimize_to_tray_on_close: Option<bool>,
        start_minimized: Option<bool>,
        log_level_filter: Option<String>,
    ) {
        {
            let mut g = self.prefs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = theme {
                if t == "dark" || t == "light" {
                    g.theme = t;
                }
            }
            if let Some(m) = minimize_to_tray_on_close {
                g.minimize_to_tray_on_close = m;
            }
            if let Some(s) = start_minimized {
                g.start_minimized = s;
            }
            if let Some(l) = log_level_filter {
                g.log_level_filter = l;
            }
            if let Err(e) = g.save(&self.workdir) {
                warn!(error = %e, "Fehler beim Speichern der App-Einstellungen");
            }
        }
        self.dispatcher.dispatch(AppEvent::StateChanged);
    }

    pub fn open_web_ui(&self) {
        let summary = self.tray_summary();
        self.open_url(&summary.primary_url);
    }

    pub fn open_url(&self, url: &str) {
        if url.starts_with("http://") || url.starts_with("https://") {
            let _ = open::that_in_background(url);
        }
    }

    pub fn open_target_path(&self, target: &str) {
        let cfg_fallback = self.load_app_config().ok();
        let path_opt: Option<PathBuf> = match target {
            "config" => Some(self.config_path.clone()),
            "data" => {
                let dbp = cfg_fallback
                    .as_ref()
                    .map(|c| c.db_path.clone())
                    .unwrap_or_else(|| self.workdir.join("data/lhmc.db"));
                dbp.parent().map(Path::to_path_buf)
            }
            "logs" => self
                .log_store
                .log_file_path()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .or_else(|| Some(self.workdir.join("data/logs"))),
            "log_file" => self.log_store.log_file_path().map(Path::to_path_buf),
            other if other.starts_with("source:") => {
                let raw = other.trim_start_matches("source:");
                let p = PathBuf::from(raw);
                if p.exists() {
                    Some(p)
                } else {
                    None
                }
            }
            _ => None,
        };

        if let Some(path) = path_opt {
            let resolved = clean_windows_path(&path);
            if resolved.exists() {
                let _ = open::that_in_background(resolved);
            } else {
                self.dispatcher.dispatch(AppEvent::Toast {
                    kind: "warn".into(),
                    message: format!("Pfad existiert noch nicht: {}", resolved.display()),
                });
            }
        }
    }

    pub fn copy_to_clipboard(&self, text: &str, toast_msg: &str) {
        match arboard::Clipboard::new().and_then(|mut cb| cb.set_text(text.to_string())) {
            Ok(()) => {
                self.dispatcher.dispatch(AppEvent::Toast {
                    kind: "ok".into(),
                    message: toast_msg.to_string(),
                });
            }
            Err(e) => {
                warn!(error = %e, "Clipboard copy failed");
                self.dispatcher.dispatch(AppEvent::Toast {
                    kind: "error".into(),
                    message: format!("Kopieren fehlgeschlagen: {e}"),
                });
            }
        }
    }

    pub fn query_logs(
        &self,
        after_id: Option<u64>,
        level: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> LogQueryResult {
        self.log_store.recent(after_id, level, query, limit)
    }

    pub fn clear_logs(&self) {
        self.log_store.clear_view();
        self.dispatcher.dispatch(AppEvent::StateChanged);
        self.dispatcher.dispatch(AppEvent::Toast {
            kind: "info".into(),
            message: "Log-Ansicht geleert (Log-Datei bleibt erhalten).".into(),
        });
    }

    pub fn copy_filtered_logs(&self, level: Option<&str>, query: Option<&str>) {
        let text = self.log_store.export_formatted(level, query);
        if text.is_empty() {
            self.dispatcher.dispatch(AppEvent::Toast {
                kind: "warn".into(),
                message: "Keine passenden Log-Einträge zum Kopieren.".into(),
            });
            return;
        }
        self.copy_to_clipboard(&text, "Gefiltertes Log in Zwischenablage kopiert.");
    }

    pub fn running_server(&self) -> Option<Arc<RunningServer>> {
        let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
        match &*guard {
            ServerSlot::Running(r) => Some(Arc::clone(r)),
            _ => None,
        }
    }

    fn invalidate_lib_cache(&self) {
        let mut g = self.cached_lib.lock().unwrap_or_else(|e| e.into_inner());
        g.refreshed_at = None;
    }

    pub fn tray_summary(&self) -> TraySummary {
        let autostart_enabled = autostart::is_enabled();
        let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
        match &*guard {
            ServerSlot::Running(server) => {
                let scans = server.state().scanner.active_scans();
                let port = server.config().port;
                let name = &server.config().server_name;
                let primary_url = format!("http://localhost:{port}");
                let is_busy = !scans.is_empty();
                let status = if is_busy {
                    TrayStatus::Busy
                } else {
                    TrayStatus::Online
                };
                let status_label = if is_busy {
                    format!("● {name} · Scannt ({} aktiv)", scans.len())
                } else {
                    format!("● {name} · Läuft (:{port})")
                };
                let lan = server
                    .state()
                    .pairing
                    .local_urls
                    .first()
                    .cloned()
                    .unwrap_or_else(|| primary_url.clone());
                let tooltip = if is_busy {
                    format!("LHMC Server – Scan läuft ({lan})")
                } else {
                    format!("LHMC Server – Läuft ({lan})")
                };
                TraySummary {
                    status,
                    status_label,
                    tooltip,
                    is_running: true,
                    is_busy,
                    autostart_enabled,
                    primary_url,
                }
            }
            ServerSlot::Starting => TraySummary {
                status: TrayStatus::Busy,
                status_label: "● LHMC Server · Startet...".into(),
                tooltip: "LHMC Server – Startet...".into(),
                is_running: false,
                is_busy: true,
                autostart_enabled,
                primary_url: "http://localhost:8484".into(),
            },
            ServerSlot::Stopping => TraySummary {
                status: TrayStatus::Busy,
                status_label: "● LHMC Server · Wird gestoppt...".into(),
                tooltip: "LHMC Server – Wird gestoppt...".into(),
                is_running: false,
                is_busy: true,
                autostart_enabled,
                primary_url: "http://localhost:8484".into(),
            },
            ServerSlot::Stopped => {
                let port = self.load_app_config().map(|c| c.port).unwrap_or(8484);
                TraySummary {
                    status: TrayStatus::Stopped,
                    status_label: "○ LHMC Server · Gestoppt".into(),
                    tooltip: "LHMC Server – Gestoppt".into(),
                    is_running: false,
                    is_busy: false,
                    autostart_enabled,
                    primary_url: format!("http://localhost:{port}"),
                }
            }
            ServerSlot::Error(err) => {
                let port = self.load_app_config().map(|c| c.port).unwrap_or(8484);
                TraySummary {
                    status: TrayStatus::Error,
                    status_label: "● LHMC Server · Fehler".into(),
                    tooltip: format!("LHMC Server – Fehler: {}", err.chars().take(60).collect::<String>()),
                    is_running: false,
                    is_busy: false,
                    autostart_enabled,
                    primary_url: format!("http://localhost:{port}"),
                }
            }
        }
    }

    pub fn build_snapshot(&self) -> DashboardSnapshot {
        let log_counts = self.log_store.counts();
        let prefs = self.prefs();
        let autostart_cmd = autostart::current_command();
        let autostart = AutostartInfo {
            enabled: autostart_cmd.is_some(),
            command: autostart_cmd,
        };

        let running_opt = self.running_server();
        let (server_state, server_error) = {
            let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
            match &*guard {
                ServerSlot::Starting => ("starting", None),
                ServerSlot::Running(_) => ("running", None),
                ServerSlot::Stopping => ("stopping", None),
                ServerSlot::Stopped => ("stopped", None),
                ServerSlot::Error(e) => ("error", Some(e.clone())),
            }
        };

        if let Some(server) = running_opt {
            let st = server.state();
            let cfg = server.config();
            let active_scans = st.scanner.active_scans();
            let scan_active = !active_scans.is_empty();

            // Refresh library stats & sources every 4s (or immediately when cache invalidated)
            let (stats, sources) = {
                let mut lib_cache = self.cached_lib.lock().unwrap_or_else(|e| e.into_inner());
                let ttl = if scan_active {
                    Duration::from_millis(1200)
                } else {
                    Duration::from_secs(4)
                };
                let stale = lib_cache
                    .refreshed_at
                    .map(|t| t.elapsed() >= ttl)
                    .unwrap_or(true);
                if stale {
                    if let Ok(s) = st.db.get_library_stats() {
                        lib_cache.stats = Some(s);
                    }
                    if let Ok(srcs) = st.db.list_storage_sources() {
                        lib_cache.sources = srcs;
                    }
                    lib_cache.refreshed_at = Some(Instant::now());
                }
                (lib_cache.stats.clone(), lib_cache.sources.clone())
            };

            let hls_sessions = self
                .runtime
                .block_on(st.transcoder.active_sessions_info());
            let metrics = st.metrics.snapshot();

            let local_url = format!("http://localhost:{}", cfg.port);
            let primary_lan_url = st.pairing.local_urls.first().cloned();
            let qr_target = primary_lan_url.as_deref().unwrap_or(&local_url);
            let qr_svg = self.get_or_build_qr_svg(qr_target);

            let db_abs = resolve_relative_to(&self.workdir, &cfg.db_path);
            let db_size_bytes = std::fs::metadata(&db_abs).map(|m| m.len()).unwrap_or(0);
            let cache_abs = resolve_relative_to(&self.workdir, &cfg.cache_dir);
            let log_file_path = self
                .log_store
                .log_file_path()
                .map(|p| clean_windows_path(p).display().to_string())
                .unwrap_or_default();

            return DashboardSnapshot {
                version: env!("CARGO_PKG_VERSION"),
                server_state,
                server_error,
                server_name: cfg.server_name.clone(),
                server_id: Some(st.pairing.server_id.clone()),
                uptime_secs: server.uptime_secs(),
                bind_addr: Some(server.bind_addr().to_string()),
                port: cfg.port,
                mdns_active: st.pairing.mdns_active,
                mdns_service_type: st.pairing.mdns_service_type.clone(),
                local_url,
                primary_lan_url,
                lan_urls: st.pairing.local_urls.clone(),
                pairing_uri: Some(st.pairing.pairing_uri.clone()),
                qr_svg,
                stats,
                sources,
                active_scans,
                hardware: Some(st.hw_caps.clone()),
                hls_sessions,
                metrics,
                log_counts,
                diagnostics: DiagnosticsInfo {
                    workdir: clean_windows_path(&self.workdir).display().to_string(),
                    config_path: clean_windows_path(&self.config_path).display().to_string(),
                    db_path: clean_windows_path(&db_abs).display().to_string(),
                    db_size_bytes,
                    cache_dir: clean_windows_path(&cache_abs).display().to_string(),
                    log_file_path,
                    log_file_size_bytes: self.log_store.log_file_size_bytes(),
                    scan_on_startup: cfg.scan_on_startup,
                    watch_enabled: cfg.watch_enabled,
                    ffprobe_enabled: cfg.ffprobe_enabled,
                },
                prefs,
                autostart,
            };
        }

        let cfg = self.load_app_config().ok();
        let port = cfg.as_ref().map(|c| c.port).unwrap_or(8484);
        let server_name = cfg
            .as_ref()
            .map(|c| c.server_name.clone())
            .unwrap_or_else(|| "LHMC Heimserver".to_string());
        let db_abs = cfg
            .as_ref()
            .map(|c| resolve_relative_to(&self.workdir, &c.db_path))
            .unwrap_or_else(|| self.workdir.join("data/lhmc.db"));
        let cache_abs = cfg
            .as_ref()
            .map(|c| resolve_relative_to(&self.workdir, &c.cache_dir))
            .unwrap_or_else(|| self.workdir.join("data/cache"));
        let log_file_path = self
            .log_store
            .log_file_path()
            .map(|p| clean_windows_path(p).display().to_string())
            .unwrap_or_default();

        DashboardSnapshot {
            version: env!("CARGO_PKG_VERSION"),
            server_state,
            server_error,
            server_name,
            server_id: None,
            uptime_secs: 0,
            bind_addr: None,
            port,
            mdns_active: false,
            mdns_service_type: "_lhmc._tcp.local.".to_string(),
            local_url: format!("http://localhost:{port}"),
            primary_lan_url: None,
            lan_urls: Vec::new(),
            pairing_uri: None,
            qr_svg: None,
            stats: None,
            sources: Vec::new(),
            active_scans: Vec::new(),
            hardware: None,
            hls_sessions: Vec::new(),
            metrics: MetricsSnapshot::default(),
            log_counts,
            diagnostics: DiagnosticsInfo {
                workdir: clean_windows_path(&self.workdir).display().to_string(),
                config_path: clean_windows_path(&self.config_path).display().to_string(),
                db_path: clean_windows_path(&db_abs).display().to_string(),
                db_size_bytes: std::fs::metadata(&db_abs).map(|m| m.len()).unwrap_or(0),
                cache_dir: clean_windows_path(&cache_abs).display().to_string(),
                log_file_path,
                log_file_size_bytes: self.log_store.log_file_size_bytes(),
                scan_on_startup: cfg.as_ref().map(|c| c.scan_on_startup).unwrap_or(true),
                watch_enabled: cfg.as_ref().map(|c| c.watch_enabled).unwrap_or(true),
                ffprobe_enabled: cfg.as_ref().map(|c| c.ffprobe_enabled).unwrap_or(false),
            },
            prefs,
            autostart,
        }
    }

    fn get_or_build_qr_svg(&self, text: &str) -> Option<String> {
        let mut g = self.cached_qr.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((ref prev_text, ref svg)) = *g {
            if prev_text == text {
                return Some(svg.clone());
            }
        }
        let svg = build_qr_svg(text)?;
        *g = Some((text.to_string(), svg.clone()));
        Some(svg)
    }
}

fn build_qr_svg(text: &str) -> Option<String> {
    let qr = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = qr.size();
    let border = 2;
    let total = size + border * 2;
    let mut path_data = String::new();
    for y in 0..size {
        for x in 0..size {
            if qr.get_module(x, y) {
                path_data.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {total} {total}" shape-rendering="crispEdges"><rect width="{total}" height="{total}" fill="#ffffff"/><path d="{path_data}" fill="#0b0e16"/></svg>"##
    ))
}

fn resolve_relative_to(base: &Path, p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

pub fn resolve_workdir_and_config(
    workdir_arg: Option<PathBuf>,
    config_arg: Option<PathBuf>,
) -> (PathBuf, PathBuf) {
    let workdir = if let Some(wd) = workdir_arg {
        clean_windows_path(&std::fs::canonicalize(&wd).unwrap_or(wd))
    } else {
        detect_project_root()
    };

    let _ = std::env::set_current_dir(&workdir);

    let config_path = if let Some(cfg) = config_arg {
        if cfg.is_absolute() {
            clean_windows_path(&cfg)
        } else {
            clean_windows_path(&workdir.join(cfg))
        }
    } else if workdir.join("lhmc.toml").exists() {
        workdir.join("lhmc.toml")
    } else if workdir.join("lhmc.local-pc.toml").exists() {
        workdir.join("lhmc.local-pc.toml")
    } else if workdir.join("lhmc.example.toml").exists() {
        workdir.join("lhmc.example.toml")
    } else {
        workdir.join("lhmc.toml")
    };

    (workdir, config_path)
}

fn has_config_marker(dir: &Path) -> bool {
    dir.join("lhmc.local-pc.toml").exists()
        || dir.join("lhmc.toml").exists()
        || dir.join("lhmc.example.toml").exists()
}

fn detect_project_root() -> PathBuf {
    if let Ok(cwd) = std::env::current_dir() {
        let clean = clean_windows_path(&cwd);
        if has_config_marker(&clean) {
            return clean;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut dir_opt = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = dir_opt {
                let clean = clean_windows_path(dir);
                if has_config_marker(&clean) {
                    return clean;
                }
                dir_opt = dir.parent();
            }
        }
    }
    std::env::current_dir()
        .map(|p| clean_windows_path(&p))
        .unwrap_or_else(|_| PathBuf::from("."))
}
