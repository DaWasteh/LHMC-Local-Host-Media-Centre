use std::collections::VecDeque;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::EnvFilter;

const RING_CAPACITY: usize = 3000;
const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub timestamp_ms: i64,
    pub time_str: String,
    pub level: String,
    pub target: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LogCounts {
    pub total_logged: u64,
    pub buffered: usize,
    pub warn_count: u64,
    pub error_count: u64,
    pub visible_warn_count: usize,
    pub visible_error_count: usize,
    pub visible_since_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogQueryResult {
    pub entries: Vec<LogEntry>,
    pub latest_id: u64,
    pub counts: LogCounts,
}

struct FileSink {
    path: PathBuf,
    prev_path: PathBuf,
    writer: Option<BufWriter<File>>,
    bytes_written: u64,
}

impl FileSink {
    fn open(path: PathBuf) -> Option<Self> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let prev_path = path.with_file_name("lhmc-server.prev.log");
        let existing_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
        Some(Self {
            path,
            prev_path,
            writer: Some(BufWriter::new(file)),
            bytes_written: existing_len,
        })
    }

    fn write_line(&mut self, date_time: &str, level: &str, target: &str, msg: &str) {
        if self.bytes_written >= MAX_LOG_FILE_BYTES {
            self.rotate();
        }
        let Some(ref mut w) = self.writer else {
            return;
        };
        let line = format!("{date_time} [{level:<5}] {target}: {msg}\n");
        if w.write_all(line.as_bytes()).is_ok() {
            let _ = w.flush();
            self.bytes_written += line.len() as u64;
        }
    }

    fn rotate(&mut self) {
        if let Some(mut w) = self.writer.take() {
            let _ = w.flush();
        }
        let _ = std::fs::remove_file(&self.prev_path);
        let _ = std::fs::rename(&self.path, &self.prev_path);
        if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&self.path) {
            self.writer = Some(BufWriter::new(file));
            self.bytes_written = 0;
        }
    }
}

struct LogStoreInner {
    entries: VecDeque<LogEntry>,
    next_id: u64,
    visible_since_id: u64,
    warn_count: u64,
    error_count: u64,
    file_sink: Option<FileSink>,
}

pub struct LogStore {
    inner: Mutex<LogStoreInner>,
    total_logged: AtomicU64,
    log_file_path: Option<PathBuf>,
}

impl LogStore {
    pub fn new(log_file_path: Option<PathBuf>) -> Arc<Self> {
        let resolved_path = log_file_path.clone();
        let file_sink = log_file_path.and_then(FileSink::open);
        Arc::new(Self {
            inner: Mutex::new(LogStoreInner {
                entries: VecDeque::with_capacity(RING_CAPACITY),
                next_id: 1,
                visible_since_id: 0,
                warn_count: 0,
                error_count: 0,
                file_sink,
            }),
            total_logged: AtomicU64::new(0),
            log_file_path: resolved_path,
        })
    }

    pub fn log_file_path(&self) -> Option<&Path> {
        self.log_file_path.as_deref()
    }

    pub fn log_file_size_bytes(&self) -> u64 {
        self.log_file_path
            .as_deref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .unwrap_or(0)
    }

    pub fn push(&self, level: &str, target: &str, raw_message: &str) {
        let level_norm = level.trim().to_ascii_uppercase();
        let clean_msg = strip_ansi(raw_message);
        let (timestamp_ms, time_str, date_time_str) = format_local_now();

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let id = guard.next_id;
        guard.next_id = guard.next_id.saturating_add(1);

        if level_norm == "WARN" {
            guard.warn_count = guard.warn_count.saturating_add(1);
        } else if level_norm == "ERROR" {
            guard.error_count = guard.error_count.saturating_add(1);
        }

        if guard.entries.len() >= RING_CAPACITY {
            guard.entries.pop_front();
        }
        guard.entries.push_back(LogEntry {
            id,
            timestamp_ms,
            time_str,
            level: level_norm.clone(),
            target: target.to_string(),
            message: clean_msg.clone(),
        });

        if let Some(ref mut sink) = guard.file_sink {
            sink.write_line(&date_time_str, &level_norm, target, &clean_msg);
        }
        self.total_logged.fetch_add(1, Ordering::Relaxed);
    }

    pub fn counts(&self) -> LogCounts {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut vis_warn = 0usize;
        let mut vis_err = 0usize;
        for e in &guard.entries {
            if e.id > guard.visible_since_id {
                if e.level == "WARN" {
                    vis_warn += 1;
                } else if e.level == "ERROR" {
                    vis_err += 1;
                }
            }
        }
        LogCounts {
            total_logged: self.total_logged.load(Ordering::Relaxed),
            buffered: guard.entries.len(),
            warn_count: guard.warn_count,
            error_count: guard.error_count,
            visible_warn_count: vis_warn,
            visible_error_count: vis_err,
            visible_since_id: guard.visible_since_id,
        }
    }

    pub fn clear_view(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.visible_since_id = guard.next_id.saturating_sub(1);
    }

    pub fn recent(
        &self,
        after_id: Option<u64>,
        level_filter: Option<&str>,
        query: Option<&str>,
        limit: usize,
    ) -> LogQueryResult {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let floor_id = after_id.unwrap_or(0).max(guard.visible_since_id);
        let q_lower = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let lvl = level_filter
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(|s| s.to_ascii_uppercase());

        let mut vis_warn = 0usize;
        let mut vis_err = 0usize;
        let mut matched: Vec<LogEntry> = Vec::new();

        for entry in &guard.entries {
            if entry.id > guard.visible_since_id {
                if entry.level == "WARN" {
                    vis_warn += 1;
                } else if entry.level == "ERROR" {
                    vis_err += 1;
                }
            }
            if entry.id <= floor_id {
                continue;
            }
            if let Some(ref f) = lvl {
                let level_ok = match f.as_str() {
                    "WARN+" => entry.level == "WARN" || entry.level == "ERROR",
                    other => entry.level == other,
                };
                if !level_ok {
                    continue;
                }
            }
            if let Some(ref q) = q_lower {
                let in_msg = entry.message.to_ascii_lowercase().contains(q);
                let in_tgt = entry.target.to_ascii_lowercase().contains(q);
                let in_lvl = entry.level.to_ascii_lowercase().contains(q);
                if !in_msg && !in_tgt && !in_lvl {
                    continue;
                }
            }
            matched.push(entry.clone());
        }

        if matched.len() > limit && limit > 0 {
            let skip = matched.len() - limit;
            matched.drain(..skip);
        }

        let latest_id = guard.next_id.saturating_sub(1);
        LogQueryResult {
            entries: matched,
            latest_id,
            counts: LogCounts {
                total_logged: self.total_logged.load(Ordering::Relaxed),
                buffered: guard.entries.len(),
                warn_count: guard.warn_count,
                error_count: guard.error_count,
                visible_warn_count: vis_warn,
                visible_error_count: vis_err,
                visible_since_id: guard.visible_since_id,
            },
        }
    }

    pub fn export_formatted(&self, level_filter: Option<&str>, query: Option<&str>) -> String {
        let res = self.recent(None, level_filter, query, RING_CAPACITY);
        let mut out = String::with_capacity(res.entries.len() * 96);
        for e in res.entries {
            out.push_str(&format!(
                "{} [{:<5}] {}: {}\n",
                e.time_str, e.level, e.target, e.message
            ));
        }
        out
    }
}

struct FieldVisitor {
    message: Option<String>,
    fields: Vec<String>,
}

impl FieldVisitor {
    fn new() -> Self {
        Self {
            message: None,
            fields: Vec::new(),
        }
    }

    fn finish(self) -> String {
        match (self.message, self.fields.is_empty()) {
            (Some(msg), true) => msg,
            (Some(msg), false) => format!("{msg} ({})", self.fields.join(", ")),
            (None, false) => self.fields.join(", "),
            (None, true) => String::new(),
        }
    }
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let raw = format!("{value:?}");
        if field.name() == "message" {
            self.message = Some(raw.trim_matches('"').to_string());
        } else {
            self.fields.push(format!("{}={raw}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(value.to_string());
        } else {
            self.fields.push(format!("{}={value}", field.name()));
        }
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields.push(format!("{}={value}", field.name()));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields.push(format!("{}={value}", field.name()));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.fields.push(format!("{}={value}", field.name()));
    }
}

pub struct BufferLogLayer {
    store: Arc<LogStore>,
}

impl BufferLogLayer {
    pub fn new(store: Arc<LogStore>) -> Self {
        Self { store }
    }
}

impl<S> Layer<S> for BufferLogLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        let level = match *meta.level() {
            Level::ERROR => "ERROR",
            Level::WARN => "WARN",
            Level::INFO => "INFO",
            Level::DEBUG => "DEBUG",
            Level::TRACE => "TRACE",
        };
        let mut visitor = FieldVisitor::new();
        event.record(&mut visitor);
        let msg = visitor.finish();
        if !msg.is_empty() {
            self.store.push(level, meta.target(), &msg);
        }
    }
}

pub fn init_tracing(log_store: Arc<LogStore>, log_to_stdout: bool) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "info,lhmc_core=debug,lhmc_server=debug,lhmc_scanner=info,lhmc_transcode=info,lhmc_discovery=info,tower_http=info,lofty=error",
        )
    });

    let stdout_layer = if log_to_stdout {
        Some(tracing_subscriber::fmt::layer().with_target(true))
    } else {
        None
    };

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(BufferLogLayer::new(log_store))
        .with(stdout_layer)
        .try_init();
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next_c in chars.by_ref() {
                if ('@'..='~').contains(&next_c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn format_local_now() -> (i64, String, String) {
    let ts_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Foundation::SYSTEMTIME;
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        let mut st = SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        unsafe {
            GetLocalTime(&mut st);
        }
        let time_str = format!(
            "{:02}:{:02}:{:02}.{:03}",
            st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
        );
        let date_time = format!(
            "{:04}-{:02}-{:02} {}",
            st.wYear, st.wMonth, st.wDay, time_str
        );
        (ts_ms, time_str, date_time)
    }

    #[cfg(not(target_os = "windows"))]
    {
        let total_secs = (ts_ms / 1000).max(0);
        let ms = (ts_ms % 1000).max(0);
        let s = total_secs % 60;
        let m = (total_secs / 60) % 60;
        let h = (total_secs / 3600) % 24;
        let time_str = format!("{h:02}:{m:02}:{s:02}.{ms:03}");
        let date_time = format!("UTC {time_str}");
        (ts_ms, time_str, date_time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_evicts_oldest_and_tracks_counts() {
        let store = LogStore::new(None);
        for i in 0..(RING_CAPACITY + 25) {
            let lvl = if i % 100 == 0 { "ERROR" } else { "INFO" };
            store.push(lvl, "test", &format!("msg-{i}"));
        }
        let res = store.recent(None, None, None, 5000);
        assert_eq!(res.entries.len(), RING_CAPACITY);
        assert_eq!(res.entries.first().unwrap().message, "msg-25");
        assert_eq!(res.entries.last().unwrap().message, format!("msg-{}", RING_CAPACITY + 24));
        assert_eq!(res.counts.total_logged, (RING_CAPACITY + 25) as u64);
        assert!(res.counts.error_count > 0);
    }

    #[test]
    fn filters_by_level_query_and_clear_view() {
        let store = LogStore::new(None);
        store.push("INFO", "lhmc_core::server", "Server started on 8484");
        store.push("WARN", "lhmc_scanner", "Drive G offline");
        store.push("ERROR", "lhmc_transcode", "\x1b[31mFFmpeg failed\x1b[0m");

        let only_err = store.recent(None, Some("ERROR"), None, 100);
        assert_eq!(only_err.entries.len(), 1);
        assert_eq!(only_err.entries[0].message, "FFmpeg failed");

        let query_res = store.recent(None, None, Some("drive"), 100);
        assert_eq!(query_res.entries.len(), 1);
        assert_eq!(query_res.entries[0].level, "WARN");

        store.clear_view();
        let after_clear = store.recent(None, None, None, 100);
        assert!(after_clear.entries.is_empty());
        assert_eq!(after_clear.counts.visible_error_count, 0);
        assert_eq!(after_clear.counts.error_count, 1);

        store.push("INFO", "lhmc_core", "Fresh message");
        let after_new = store.recent(None, None, None, 100);
        assert_eq!(after_new.entries.len(), 1);
        assert_eq!(after_new.entries[0].message, "Fresh message");
    }
}
