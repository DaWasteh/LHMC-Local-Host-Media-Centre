use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use lhmc_parser::ext_lower;
use notify::event::ModifyKind;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};

use crate::MediaScanner;

/// Cloneable handle that lets internal LHMC writers (such as the ID3/FLAC/MP4 cover-art embedder)
/// suppress watcher events for paths they just modified, preventing self-triggered HDD rescan storms!
#[derive(Clone, Default)]
pub struct WatcherSuppressor {
    entries: Arc<StdMutex<HashMap<String, Instant>>>,
}

impl WatcherSuppressor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn suppress_path(&self, path: &Path, ttl: Duration) {
        let key = normalize_watch_key(path);
        let until = Instant::now() + ttl;
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if guard.len() > 2048 {
            guard.retain(|_, exp| *exp > now);
        }
        guard.insert(key, until);
    }

    pub fn is_suppressed(&self, path: &Path) -> bool {
        let key = normalize_watch_key(path);
        let now = Instant::now();
        let mut guard = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(&exp) = guard.get(&key) {
            if exp > now {
                return true;
            }
            guard.remove(&key);
        }
        false
    }
}

fn normalize_watch_key(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

fn is_relevant_media_event_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    // Ignore temporary, system, database, and hidden files
    if lower.starts_with('.')
        || lower.ends_with(".tmp")
        || lower.ends_with(".part")
        || lower.ends_with(".crdownload")
        || lower.ends_with(".db-wal")
        || lower.ends_with(".db-shm")
        || matches!(lower.as_str(), "thumbs.db" | "desktop.ini" | ".ds_store")
    {
        return false;
    }
    // Directories (or deleted paths without extensions) should trigger check
    let Some(ext) = ext_lower(path) else {
        return true;
    };
    let e = ext.as_str();
    lhmc_parser::VIDEO_EXTENSIONS.contains(&e)
        || lhmc_parser::AUDIO_EXTENSIONS.contains(&e)
        || lhmc_parser::BOOK_EXTENSIONS.contains(&e)
        || lhmc_parser::PHOTO_RAW_EXTENSIONS.contains(&e)
        || lhmc_parser::PHOTO_STANDARD_EXTENSIONS.contains(&e)
        || lhmc_parser::SUBTITLE_EXTENSIONS.contains(&e)
        || matches!(e, "nfo")
}

/// Debounced real-time filesystem watcher across all online, watch-enabled storage sources.
pub struct LibraryWatcher {
    scanner: Arc<MediaScanner>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    watched_roots: Arc<Mutex<HashMap<PathBuf, String>>>,
    suppressor: WatcherSuppressor,
    bg_task: Mutex<Option<JoinHandle<()>>>,
}

impl LibraryWatcher {
    pub fn start(scanner: Arc<MediaScanner>) -> Result<Arc<Self>, notify::Error> {
        let (tx, mut rx) = mpsc::unbounded_channel::<PathBuf>();
        let watched_roots: Arc<Mutex<HashMap<PathBuf, String>>> = Arc::new(Mutex::new(HashMap::new()));
        let suppressor = WatcherSuppressor::new();
        let cb_suppressor = suppressor.clone();

        let notify_watcher = RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| {
                if let Ok(event) = res {
                    let interesting = matches!(
                        event.kind,
                        EventKind::Create(_)
                            | EventKind::Remove(_)
                            | EventKind::Modify(ModifyKind::Data(_))
                            | EventKind::Modify(ModifyKind::Name(_))
                            | EventKind::Modify(ModifyKind::Any)
                    );
                    if !interesting {
                        return;
                    }
                    for path in event.paths {
                        if cb_suppressor.is_suppressed(&path) {
                            continue;
                        }
                        if !is_relevant_media_event_path(&path) {
                            continue;
                        }
                        let _ = tx.send(path);
                    }
                }
            },
            Config::default(),
        )?;

        let scanner_bg = Arc::clone(&scanner);
        let roots_bg = Arc::clone(&watched_roots);

        let handle = tokio::spawn(async move {
            let mut pending_sources: HashSet<String> = HashSet::new();
            // 5s debounce prevents thrashing spinning HDDs during bulk copies / downloads
            let debounce = Duration::from_secs(5);

            loop {
                let first_path = match rx.recv().await {
                    Some(p) => p,
                    None => break,
                };
                collect_matching_source(&roots_bg, &first_path, &mut pending_sources).await;

                // Drain burst of FS events during debounce window
                let deadline = tokio::time::Instant::now() + debounce;
                loop {
                    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match tokio::time::timeout(remaining, rx.recv()).await {
                        Ok(Some(p)) => {
                            collect_matching_source(&roots_bg, &p, &mut pending_sources).await;
                        }
                        Ok(None) => return,
                        Err(_) => break,
                    }
                }

                for source_id in pending_sources.drain() {
                    let sc = Arc::clone(&scanner_bg);
                    let sid = source_id.clone();
                    debug!(source_id = %sid, "File-watcher triggering incremental source rescan");
                    let res = tokio::task::spawn_blocking(move || sc.scan_source(&sid, "watcher")).await;
                    match res {
                        Ok(Ok(report)) => {
                            if report.files_added > 0
                                || report.files_updated > 0
                                || report.files_moved > 0
                                || report.files_marked_offline > 0
                            {
                                info!(
                                    source = %report.source_name,
                                    added = report.files_added,
                                    updated = report.files_updated,
                                    moved = report.files_moved,
                                    offline = report.files_marked_offline,
                                    "Watcher incremental scan finished"
                                );
                            }
                        }
                        Ok(Err(e)) => warn!(source_id = %source_id, error = %e, "Watcher scan error"),
                        Err(e) => warn!(source_id = %source_id, error = %e, "Watcher task join error"),
                    }
                }
            }
        });

        let lw = Arc::new(Self {
            scanner,
            watcher: Mutex::new(Some(notify_watcher)),
            watched_roots,
            suppressor,
            bg_task: Mutex::new(Some(handle)),
        });

        Ok(lw)
    }

    pub fn suppressor(&self) -> WatcherSuppressor {
        self.suppressor.clone()
    }

    pub fn suppress_path(&self, path: &Path, ttl: Duration) {
        self.suppressor.suppress_path(path, ttl);
    }

    /// Synchronizes OS directory watches with all watch-enabled, currently reachable storage sources.
    pub async fn sync_watches(&self) {
        let sources = match self.scanner.db().list_storage_sources() {
            Ok(s) => s,
            Err(e) => {
                warn!(error = %e, "Failed to load storage sources for watcher sync");
                return;
            }
        };

        let mut watcher_guard = self.watcher.lock().await;
        let Some(watcher) = watcher_guard.as_mut() else {
            return;
        };
        let mut roots_guard = self.watched_roots.lock().await;

        let desired: HashMap<PathBuf, String> = sources
            .into_iter()
            .filter(|s| s.watch_enabled)
            .map(|s| (PathBuf::from(&s.root_path), s.id))
            .filter(|(p, _)| p.exists() && p.is_dir())
            .collect();

        // Unwatch removed or newly offline roots
        let to_remove: Vec<PathBuf> = roots_guard
            .keys()
            .filter(|p| !desired.contains_key(*p))
            .cloned()
            .collect();
        for path in to_remove {
            let _ = watcher.unwatch(&path);
            roots_guard.remove(&path);
            info!(path = %path.display(), "Stopped watching storage source");
        }

        // Watch newly added / reconnected roots
        for (path, source_id) in desired {
            if let std::collections::hash_map::Entry::Vacant(entry) = roots_guard.entry(path) {
                match watcher.watch(entry.key(), RecursiveMode::Recursive) {
                    Ok(()) => {
                        info!(path = %entry.key().display(), source_id = %source_id, "Watching storage source for new media");
                        entry.insert(source_id);
                    }
                    Err(e) => {
                        warn!(path = %entry.key().display(), error = %e, "Unable to watch storage source");
                    }
                }
            }
        }
    }

    pub async fn stop(&self) {
        {
            let mut w = self.watcher.lock().await;
            *w = None;
        }
        if let Some(handle) = self.bg_task.lock().await.take() {
            handle.abort();
        }
    }
}

async fn collect_matching_source(
    watched_roots: &Arc<Mutex<HashMap<PathBuf, String>>>,
    changed_path: &Path,
    out: &mut HashSet<String>,
) {
    let guard = watched_roots.lock().await;
    for (root, source_id) in guard.iter() {
        if changed_path.starts_with(root) {
            out.insert(source_id.clone());
        }
    }
}
