use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use lhmc_db::Database;
use lhmc_discovery::{DiscoveryConfig, DiscoveryHandle};
use lhmc_metadata::MediaCacheManager;
use lhmc_scanner::watcher::LibraryWatcher;
use lhmc_scanner::{MediaScanner, ScannerConfig};
use lhmc_transcode::{HardwareCapabilities, TranscodeManager};
use tokio::sync::{oneshot, watch};
use tracing::{error, info, warn};

use crate::api::{build_router, spawn_background_music_tag_indexer, AppState, ParentAuthState};
use crate::artwork_job::ArtworkJobManager;
use crate::config::{AppConfig, CliArgs};
use crate::metrics::ServerMetrics;

pub struct RunningServer {
    state: AppState,
    config: AppConfig,
    config_path: PathBuf,
    bind_addr: SocketAddr,
    started_at_ms: i64,
    shutdown_tx: Mutex<Option<oneshot::Sender<()>>>,
    bg_cancel_tx: watch::Sender<bool>,
    done_rx: Mutex<Option<oneshot::Receiver<()>>>,
}

impl RunningServer {
    pub fn state(&self) -> &AppState {
        &self.state
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn bind_addr(&self) -> SocketAddr {
        self.bind_addr
    }

    pub fn started_at_ms(&self) -> i64 {
        self.started_at_ms
    }

    pub fn uptime_secs(&self) -> u64 {
        let now = now_unix_ms();
        ((now - self.started_at_ms).max(0) / 1000) as u64
    }

    pub async fn shutdown(&self) {
        let _ = self.bg_cancel_tx.send(true);
        if let Some(tx) = self.shutdown_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        let rx = self.done_rx.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(rx) = rx {
            let _ = tokio::time::timeout(Duration::from_secs(8), rx).await;
        }
    }
}

pub async fn start_server(cfg: AppConfig, config_path: PathBuf) -> Result<RunningServer> {
    info!(
        version = env!("CARGO_PKG_VERSION"),
        server_name = %cfg.server_name,
        db = %cfg.db_path.display(),
        cache = %cfg.cache_dir.display(),
        "Starting LHMC Media-Core Server"
    );

    // 1. Initialize SQLite database (WAL + FTS5 + migrations)
    let db = Database::open(&cfg.db_path)?;
    let server_id = db.ensure_server_id()?;

    // 2. Register configured storage sources from TOML / CLI
    for src in &cfg.initial_sources {
        let saved = db.upsert_storage_source(src)?;
        info!(
            source = %saved.name,
            root = %saved.root_path,
            library_type = %saved.library_type,
            is_hdd = saved.is_hdd,
            "Registered configured storage source"
        );
    }

    // 3. Probe FFmpeg / GPU hardware encoders once at startup
    let hw_caps = tokio::task::spawn_blocking(HardwareCapabilities::detect).await?;

    // 4. Bind HTTP TCP port BEFORE starting background watchers, mDNS, or scans
    let bind_addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port)
        .parse()
        .with_context(|| format!("Ungültige Host/Port-Adresse: {}:{}", cfg.host, cfg.port))?;
    let listener = match tokio::net::TcpListener::bind(bind_addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            anyhow::bail!(
                "Port {} ({}) ist bereits belegt. Läuft bereits eine andere LHMC-Server-Instanz?",
                cfg.port,
                cfg.host
            );
        }
        Err(e) => {
            return Err(e).with_context(|| format!("Fehler beim Binden von {bind_addr}"));
        }
    };

    // 5. Initialize SSD cache manager & on-the-fly HLS transcoder
    let cache = MediaCacheManager::new(&cfg.cache_dir);
    let transcoder = TranscodeManager::new(&cfg.cache_dir);

    // 6. Initialize HDD-optimized Multi-Drive Media Scanner & optional real-time File Watcher
    let scanner = Arc::new(MediaScanner::new(
        db.clone(),
        ScannerConfig {
            ffprobe_enabled: cfg.ffprobe_enabled,
            ignore_samples: true,
            parse_epub_metadata: true,
        },
    ));

    let watcher = if cfg.watch_enabled {
        match LibraryWatcher::start(Arc::clone(&scanner)) {
            Ok(w) => {
                w.sync_watches().await;
                Some(w)
            }
            Err(e) => {
                warn!(error = %e, "Real-time filesystem watcher could not start");
                None
            }
        }
    } else {
        None
    };

    // 7. Optional startup scan (runs in background so HTTP API is immediately available)
    if cfg.scan_on_startup {
        let sc = Arc::clone(&scanner);
        let watcher_clone = watcher.clone();
        tokio::spawn(async move {
            let res = tokio::task::spawn_blocking(move || sc.scan_all_sources("startup")).await;
            match res {
                Ok(Ok(reports)) => {
                    info!(sources_scanned = reports.len(), "Startup media scan finished");
                    if let Some(w) = watcher_clone {
                        w.sync_watches().await;
                    }
                }
                Ok(Err(e)) => warn!(error = %e, "Startup media scan failed"),
                Err(e) => warn!(error = %e, "Startup scan join error"),
            }
        });
    }

    // 8. Start mDNS / DNS-SD local discovery (_lhmc._tcp.local.) + QR pairing info
    let discovery = DiscoveryHandle::start(&DiscoveryConfig {
        server_id,
        server_name: cfg.server_name.clone(),
        http_port: cfg.port,
        version: env!("CARGO_PKG_VERSION").to_string(),
        mdns_enabled: cfg.mdns_enabled,
    });
    let pairing = discovery.pairing_info().clone();

    info!(
        pairing_uri = %pairing.pairing_uri,
        local_urls = ?pairing.local_urls,
        "Client pairing ready (zero-cloud LAN auto-discovery)"
    );

    // 9. Build Axum state & router
    let watcher_suppressor = watcher.as_ref().map(|w| w.suppressor());
    let music_tag_running = Arc::new(AtomicBool::new(false));
    let state = AppState {
        db: db.clone(),
        scanner,
        watcher: watcher.clone(),
        pairing,
        hw_caps,
        cache,
        transcoder: transcoder.clone(),
        artwork_jobs: ArtworkJobManager::new(watcher_suppressor),
        parent_auth: ParentAuthState::new(),
        subtitle_sem: Arc::new(tokio::sync::Semaphore::new(2)),
        analysis_sem: Arc::new(tokio::sync::Semaphore::new(2)),
        music_tag_running: Arc::clone(&music_tag_running),
        metrics: ServerMetrics::new(),
    };
    let app = build_router(state.clone());

    let (bg_cancel_tx, mut bg_cancel_rx) = watch::channel(false);

    // Gently index any unparsed music ID3 album/genre tags sequentially after boot
    {
        let db_music = db.clone();
        let flag_music = Arc::clone(&music_tag_running);
        tokio::spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(12)) => {}
                _ = bg_cancel_rx.changed() => return,
            }
            if *bg_cancel_rx.borrow() {
                return;
            }
            if let Ok(pending) = db_music.list_untagged_music_items(1) {
                if !pending.is_empty() {
                    spawn_background_music_tag_indexer(db_music, flag_music);
                }
            }
        });
    }

    info!(address = %bind_addr, "LHMC Media-Core HTTP API listening");

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let (done_tx, done_rx) = oneshot::channel::<()>();

    let transcoder_shutdown = transcoder.clone();
    let watcher_shutdown = watcher.clone();
    let db_shutdown = db.clone();

    tokio::spawn(async move {
        let serve_res = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .await;

        if let Err(e) = serve_res {
            error!(error = %e, "HTTP server exited with error");
        }

        info!("Shutting down LHMC Media-Core cleanly...");
        transcoder_shutdown.shutdown_all().await;
        if let Some(w) = watcher_shutdown {
            w.stop().await;
        }
        discovery.shutdown();
        if let Err(e) = db_shutdown.checkpoint() {
            warn!(error = %e, "WAL checkpoint error on shutdown");
        }
        info!("LHMC Media-Core stopped");
        let _ = done_tx.send(());
    });

    Ok(RunningServer {
        state,
        config: cfg,
        config_path,
        bind_addr,
        started_at_ms: now_unix_ms(),
        shutdown_tx: Mutex::new(Some(shutdown_tx)),
        bg_cancel_tx,
        done_rx: Mutex::new(Some(done_rx)),
    })
}

pub async fn run_headless(cli: CliArgs) -> Result<()> {
    let config_path = cli.config.clone();
    let cfg = AppConfig::load(cli)?;
    let server = start_server(cfg, config_path).await?;
    shutdown_signal().await;
    server.shutdown().await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
