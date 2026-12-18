use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::log_store::format_local_now;

const MAX_CLIENTS: usize = 64;
const MAX_HTTP_ERRORS: usize = 20;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientActivity {
    pub ip: String,
    pub device_label: String,
    pub user_agent: String,
    pub last_path: String,
    pub last_status: u16,
    pub last_seen_ms: i64,
    pub request_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpErrorEvent {
    pub timestamp_ms: i64,
    pub time_str: String,
    pub ip: String,
    pub method: String,
    pub path: String,
    pub status: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub requests_total: u64,
    pub requests_4xx: u64,
    pub requests_5xx: u64,
    pub active_requests: usize,
    pub clients: Vec<ClientActivity>,
    pub recent_http_errors: Vec<HttpErrorEvent>,
}

struct MetricsInner {
    clients: HashMap<String, ClientActivity>,
    recent_http_errors: VecDeque<HttpErrorEvent>,
}

#[derive(Clone)]
pub struct ServerMetrics {
    requests_total: Arc<AtomicU64>,
    requests_4xx: Arc<AtomicU64>,
    requests_5xx: Arc<AtomicU64>,
    active_requests: Arc<AtomicUsize>,
    inner: Arc<Mutex<MetricsInner>>,
}

impl Default for ServerMetrics {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ActiveRequestGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for ActiveRequestGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::Relaxed);
    }
}

impl ServerMetrics {
    pub fn new() -> Self {
        Self {
            requests_total: Arc::new(AtomicU64::new(0)),
            requests_4xx: Arc::new(AtomicU64::new(0)),
            requests_5xx: Arc::new(AtomicU64::new(0)),
            active_requests: Arc::new(AtomicUsize::new(0)),
            inner: Arc::new(Mutex::new(MetricsInner {
                clients: HashMap::new(),
                recent_http_errors: VecDeque::with_capacity(MAX_HTTP_ERRORS),
            })),
        }
    }

    pub fn enter_request(&self) -> ActiveRequestGuard {
        self.active_requests.fetch_add(1, Ordering::Relaxed);
        ActiveRequestGuard {
            counter: Arc::clone(&self.active_requests),
        }
    }

    pub fn record_request(
        &self,
        ip: &str,
        user_agent: &str,
        method: &str,
        path: &str,
        status: u16,
    ) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
        if (400..500).contains(&status) {
            self.requests_4xx.fetch_add(1, Ordering::Relaxed);
        } else if status >= 500 {
            self.requests_5xx.fetch_add(1, Ordering::Relaxed);
        }

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);

        let device_label = classify_user_agent(user_agent);
        let client_key = format!("{ip}|{device_label}");

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.clients.contains_key(&client_key) && guard.clients.len() >= MAX_CLIENTS {
            if let Some(oldest_key) = guard
                .clients
                .iter()
                .min_by_key(|(_, c)| c.last_seen_ms)
                .map(|(k, _)| k.clone())
            {
                guard.clients.remove(&oldest_key);
            }
        }

        let entry = guard.clients.entry(client_key).or_insert_with(|| ClientActivity {
            ip: ip.to_string(),
            device_label,
            user_agent: user_agent.chars().take(180).collect(),
            last_path: path.to_string(),
            last_status: status,
            last_seen_ms: now_ms,
            request_count: 0,
        });

        if !user_agent.is_empty() && entry.user_agent != user_agent {
            entry.user_agent = user_agent.chars().take(180).collect();
        }

        entry.last_path = path.chars().take(120).collect();
        entry.last_status = status;
        entry.last_seen_ms = now_ms;
        entry.request_count = entry.request_count.saturating_add(1);

        if status >= 500 || (status >= 400 && status != 401 && status != 403 && path.starts_with("/api/")) {
            let (ts_ms, time_str, _) = format_local_now();
            if guard.recent_http_errors.len() >= MAX_HTTP_ERRORS {
                guard.recent_http_errors.pop_front();
            }
            guard.recent_http_errors.push_back(HttpErrorEvent {
                timestamp_ms: ts_ms,
                time_str,
                ip: ip.to_string(),
                method: method.to_string(),
                path: path.chars().take(120).collect(),
                status,
            });
        }
    }

    pub fn snapshot(&self) -> MetricsSnapshot {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut clients: Vec<ClientActivity> = guard.clients.values().cloned().collect();
        clients.sort_by_key(|a| std::cmp::Reverse(a.last_seen_ms));
        let recent_http_errors: Vec<HttpErrorEvent> =
            guard.recent_http_errors.iter().rev().cloned().collect();

        MetricsSnapshot {
            requests_total: self.requests_total.load(Ordering::Relaxed),
            requests_4xx: self.requests_4xx.load(Ordering::Relaxed),
            requests_5xx: self.requests_5xx.load(Ordering::Relaxed),
            active_requests: self.active_requests.load(Ordering::Relaxed),
            clients,
            recent_http_errors,
        }
    }
}

pub fn classify_user_agent(ua: &str) -> String {
    let low = ua.to_ascii_lowercase();
    if low.is_empty() {
        return "Unbekanntes Gerät".to_string();
    }
    if low.contains("web0s") || low.contains("webos") || low.contains("netcast") || low.contains("chrome/53.") {
        return "LG webOS Smart-TV".to_string();
    }
    if low.contains("tizen") || low.contains("smart-tv") {
        return "Samsung Smart-TV".to_string();
    }
    if low.contains("lhmc-hub") {
        return "LHMC Desktop Hub".to_string();
    }
    if low.contains("android") {
        if low.contains("tv") || low.contains("bravia") || low.contains("shield") || low.contains("aft") {
            return "Android TV".to_string();
        }
        return "Android Gerät".to_string();
    }
    if low.contains("ipad") {
        return "iPad".to_string();
    }
    if low.contains("iphone") {
        return "iPhone".to_string();
    }
    if low.contains("edg/") {
        return "Microsoft Edge".to_string();
    }
    if low.contains("firefox/") {
        return "Firefox".to_string();
    }
    if low.contains("chrome/") || low.contains("chromium/") {
        return "Chrome / WebView".to_string();
    }
    if low.contains("safari/") {
        return "Safari".to_string();
    }
    if low.contains("powershell") || low.contains("curl") || low.contains("reqwest") {
        return "Lokaler Dienst / CLI".to_string();
    }
    "Netzwerk-Client".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_devices() {
        assert_eq!(
            classify_user_agent("Mozilla/5.0 (Web0S; Linux/SmartTV) AppleWebKit/537.36 Chrome/53.0.2785.34"),
            "LG webOS Smart-TV"
        );
        assert_eq!(
            classify_user_agent("Mozilla/5.0 (Linux; Android 14; Pixel 8)"),
            "Android Gerät"
        );
        assert_eq!(
            classify_user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Edg/130.0.0.0"),
            "Microsoft Edge"
        );
    }

    #[test]
    fn records_requests_and_errors() {
        let m = ServerMetrics::new();
        {
            let _g = m.enter_request();
            assert_eq!(m.snapshot().active_requests, 1);
        }
        m.record_request("192.168.1.42", "Web0S Chrome/53.0", "GET", "/api/v1/home", 200);
        m.record_request("192.168.1.42", "Web0S Chrome/53.0", "GET", "/api/v1/media/bad", 500);
        let snap = m.snapshot();
        assert_eq!(snap.active_requests, 0);
        assert_eq!(snap.requests_total, 2);
        assert_eq!(snap.requests_5xx, 1);
        assert_eq!(snap.clients.len(), 1);
        assert_eq!(snap.clients[0].device_label, "LG webOS Smart-TV");
        assert_eq!(snap.recent_http_errors.len(), 1);
    }
}
