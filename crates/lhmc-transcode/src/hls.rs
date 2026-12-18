use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tracing::{info, warn};
use uuid::Uuid;

use crate::hw::encoder_args;
use crate::negotiator::{PlaybackDecision, PlaybackMode, SubtitleDeliveryMode};

const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_CONCURRENT_HLS_SESSIONS: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveHlsSessionInfo {
    pub session_id: String,
    pub source_name: String,
    pub mode: String,
    pub encoder: String,
    pub age_secs: u64,
    pub idle_secs: u64,
}

#[derive(Debug, Error)]
pub enum TranscodeError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg failed to start HLS pipeline: {0}")]
    FfmpegStart(String),
    #[error("hls session not found")]
    SessionNotFound,
}

struct ActiveHlsSession {
    work_dir: PathBuf,
    log_path: PathBuf,
    child: Child,
    source_name: String,
    mode: String,
    encoder: String,
    started_at: Instant,
    last_accessed: Instant,
}

/// Manages on-the-fly FFmpeg HLS (`fMP4`) Remux & Hardware-Transcode sessions with automatic
/// GPU→software fallback and idle process reaping so zero orphan FFmpeg processes stay alive.
#[derive(Clone)]
pub struct TranscodeManager {
    hls_root: PathBuf,
    logs_root: PathBuf,
    sessions: Arc<Mutex<HashMap<String, ActiveHlsSession>>>,
}

impl TranscodeManager {
    pub fn new(cache_root: impl AsRef<Path>) -> Self {
        let hls_root = cache_root.as_ref().join("hls");
        let logs_root = hls_root.join("_logs");
        let _ = std::fs::create_dir_all(&hls_root);
        let _ = std::fs::create_dir_all(&logs_root);
        let mgr = Self {
            hls_root,
            logs_root,
            sessions: Arc::new(Mutex::new(HashMap::new())),
        };
        mgr.spawn_reaper();
        mgr
    }

    fn spawn_reaper(&self) {
        let sessions = Arc::clone(&self.sessions);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(30));
            loop {
                interval.tick().await;
                let now = Instant::now();
                let mut guard = sessions.lock().await;
                let expired: Vec<String> = guard
                    .iter()
                    .filter(|(_, s)| now.duration_since(s.last_accessed) > SESSION_IDLE_TIMEOUT)
                    .map(|(k, _)| k.clone())
                    .collect();

                for id in expired {
                    if let Some(mut sess) = guard.remove(&id) {
                        let _ = sess.child.kill().await;
                        let _ = std::fs::remove_dir_all(&sess.work_dir);
                        let _ = std::fs::remove_file(&sess.log_path);
                        info!(session_id = %id, "Reaped idle HLS transcode session");
                    }
                }
            }
        });
    }

    /// Starts an on-the-fly HLS (`fMP4` / `EVENT` playlist) Remux or Hardware-Transcode session
    /// and waits until `index.m3u8`, `init.mp4`, and `seg_00000.m4s` are ready on disk.
    /// If a hardware encoder fails on exotic inputs (e.g. Hi10P or odd dimensions), automatically
    /// falls back to `libx264` so mobile & TV clients never hang in infinite buffering!
    pub async fn start_hls_session(
        &self,
        source_path: &Path,
        decision: &PlaybackDecision,
        start_secs: f64,
        max_bitrate_bps: Option<i64>,
    ) -> Result<String, TranscodeError> {
        // Enforce bounded concurrency to prevent CPU/HDD/RAM DoS from runaway HLS session starts
        {
            let mut guard = self.sessions.lock().await;
            while guard.len() >= MAX_CONCURRENT_HLS_SESSIONS {
                if let Some(oldest_id) = guard
                    .iter()
                    .min_by_key(|(_, s)| s.last_accessed)
                    .map(|(k, _)| k.clone())
                {
                    if let Some(mut sess) = guard.remove(&oldest_id) {
                        let _ = sess.child.kill().await;
                        let _ = std::fs::remove_dir_all(&sess.work_dir);
                        let _ = std::fs::remove_file(&sess.log_path);
                        info!(session_id = %oldest_id, "Evicted oldest HLS session at concurrency cap");
                    }
                } else {
                    break;
                }
            }
        }

        let session_id = Uuid::new_v4().to_string();
        let work_dir = self.hls_root.join(&session_id);
        let log_path = self.logs_root.join(format!("{session_id}.log"));
        std::fs::create_dir_all(&work_dir)?;
        let _ = std::fs::create_dir_all(&self.logs_root);

        let abs_source =
            std::fs::canonicalize(source_path).unwrap_or_else(|_| source_path.to_path_buf());

        let (mut child, ready) = self
            .spawn_and_warmup(
                &work_dir,
                &log_path,
                &abs_source,
                decision,
                start_secs,
                max_bitrate_bps,
                false,
            )
            .await?;

        // Automatic software fallback if GPU hardware encoder or remux exited early with an error
        let mut used_sw_fallback = false;
        if !ready {
            let exited_badly = matches!(child.try_wait(), Ok(Some(st)) if !st.success());
            let already_sw = decision.video_encoder.as_deref() == Some("libx264")
                && decision.mode == PlaybackMode::HardwareTranscode;
            if exited_badly && !already_sw {
                let err_tail = read_ffmpeg_log_tail(&log_path);
                warn!(
                    session_id = %session_id,
                    mode = ?decision.mode,
                    encoder = ?decision.video_encoder,
                    ffmpeg_err = %err_tail,
                    "Primary HLS pipeline failed — automatically falling back to libx264 ultrafast"
                );
                let _ = child.kill().await;
                clear_hls_outputs(&work_dir);
                used_sw_fallback = true;
                let (sw_child, sw_ready) = self
                    .spawn_and_warmup(
                        &work_dir,
                        &log_path,
                        &abs_source,
                        decision,
                        start_secs,
                        max_bitrate_bps,
                        true,
                    )
                    .await?;
                child = sw_child;
                if !sw_ready {
                    let sw_err = read_ffmpeg_log_tail(&log_path);
                    warn!(session_id = %session_id, ffmpeg_err = %sw_err, "Fallback libx264 HLS warmup incomplete");
                }
            }
        }

        let source_name = abs_source
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Stream")
            .to_string();
        let mode_label = if used_sw_fallback {
            "HardwareTranscode (SW-Fallback)".to_string()
        } else {
            format!("{:?}", decision.mode)
        };
        let encoder_label = if used_sw_fallback {
            "libx264 (fallback)".to_string()
        } else if let Some(ref enc) = decision.video_encoder {
            enc.clone()
        } else if decision.video_copy {
            "copy (remux)".to_string()
        } else {
            "aac (audio-only)".to_string()
        };
        let now = Instant::now();

        {
            let mut guard = self.sessions.lock().await;
            guard.insert(
                session_id.clone(),
                ActiveHlsSession {
                    work_dir: work_dir.clone(),
                    log_path,
                    child,
                    source_name,
                    mode: mode_label,
                    encoder: encoder_label,
                    started_at: now,
                    last_accessed: now,
                },
            );
        }

        info!(
            session_id = %session_id,
            mode = ?decision.mode,
            file = %abs_source.display(),
            "Started on-the-fly HLS fMP4 EVENT session"
        );
        Ok(session_id)
    }

    #[allow(clippy::too_many_arguments)]
    async fn spawn_and_warmup(
        &self,
        work_dir: &Path,
        log_path: &Path,
        abs_source: &Path,
        decision: &PlaybackDecision,
        start_secs: f64,
        max_bitrate_bps: Option<i64>,
        force_sw_h264: bool,
    ) -> Result<(Child, bool), TranscodeError> {
        let args = build_ffmpeg_hls_args(
            abs_source,
            decision,
            start_secs,
            max_bitrate_bps,
            force_sw_h264,
        );

        let stderr_cfg = std::fs::File::create(log_path)
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null());

        let mut cmd = Command::new("ffmpeg");
        cmd.current_dir(work_dir)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr_cfg)
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd
            .spawn()
            .map_err(|e| TranscodeError::FfmpegStart(e.to_string()))?;

        let playlist_path = work_dir.join("index.m3u8");
        let init_path = work_dir.join("init.mp4");
        let seg0_path = work_dir.join("seg_00000.m4s");
        let seg1_path = work_dir.join("seg_00001.m4s");

        // Wait up to 12s until playlist + init.mp4 + seg_00000 are ready, PLUS a short grace window
        // (up to 2.5s) for seg_00001 so the very first EVENT playlist delivered to hls.js already
        // contains >= 2 segments (prevents 10-12s EXT-X-TARGETDURATION playlist refresh stalls!).
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut seg0_ready_at: Option<Instant> = None;
        while Instant::now() < deadline {
            if playlist_path.exists() && init_path.exists() && seg0_path.exists() {
                if seg1_path.exists() {
                    return Ok((child, true));
                }
                let first_ready = *seg0_ready_at.get_or_insert_with(Instant::now);
                if first_ready.elapsed() >= Duration::from_millis(2500) {
                    return Ok((child, true));
                }
            }
            if let Ok(Some(status)) = child.try_wait() {
                // Finished very short clip cleanly?
                if status.success() && playlist_path.exists() {
                    return Ok((child, true));
                }
                return Ok((child, false));
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        let ready = playlist_path.exists() && init_path.exists();
        Ok((child, ready))
    }

    pub async fn resolve_session_file(
        &self,
        session_id: &str,
        file_name: &str,
    ) -> Result<PathBuf, TranscodeError> {
        // Strict allowlist guard: blocks Windows drive-relative paths (`C:foo`, `L:config.toml`),
        // path traversal (`..`, `/`, `\`), `ffmpeg.log`, and bogus filenames (eliminates 8s DoS wait!)
        if !is_valid_hls_filename(file_name) {
            return Err(TranscodeError::SessionNotFound);
        }

        let work_dir = {
            let mut guard = self.sessions.lock().await;
            let sess = guard
                .get_mut(session_id)
                .ok_or(TranscodeError::SessionNotFound)?;
            sess.last_accessed = Instant::now();
            sess.work_dir.clone()
        };

        let target = work_dir.join(file_name);
        // If client requests the next segment slightly ahead of FFmpeg, wait cleanly (up to 8s)
        let deadline = Instant::now() + Duration::from_secs(8);
        while !target.exists() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        if target.exists() {
            let canon_root =
                std::fs::canonicalize(&work_dir).map_err(|_| TranscodeError::SessionNotFound)?;
            let canon_target =
                std::fs::canonicalize(&target).map_err(|_| TranscodeError::SessionNotFound)?;
            if !canon_target.starts_with(&canon_root) {
                return Err(TranscodeError::SessionNotFound);
            }
            Ok(canon_target)
        } else {
            Err(TranscodeError::SessionNotFound)
        }
    }

    pub async fn stop_session(&self, session_id: &str) -> bool {
        let mut guard = self.sessions.lock().await;
        if let Some(mut sess) = guard.remove(session_id) {
            let _ = sess.child.kill().await;
            let _ = std::fs::remove_dir_all(&sess.work_dir);
            let _ = std::fs::remove_file(&sess.log_path);
            true
        } else {
            false
        }
    }

    pub async fn active_sessions_info(&self) -> Vec<ActiveHlsSessionInfo> {
        let guard = self.sessions.lock().await;
        let now = Instant::now();
        let mut out: Vec<ActiveHlsSessionInfo> = guard
            .iter()
            .map(|(id, sess)| ActiveHlsSessionInfo {
                session_id: id.clone(),
                source_name: sess.source_name.clone(),
                mode: sess.mode.clone(),
                encoder: sess.encoder.clone(),
                age_secs: now.duration_since(sess.started_at).as_secs(),
                idle_secs: now.duration_since(sess.last_accessed).as_secs(),
            })
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.age_secs));
        out
    }

    pub async fn shutdown_all(&self) {
        let mut guard = self.sessions.lock().await;
        for (id, mut sess) in guard.drain() {
            let _ = sess.child.kill().await;
            let _ = std::fs::remove_dir_all(&sess.work_dir);
            let _ = std::fs::remove_file(&sess.log_path);
            info!(session_id = %id, "Stopped HLS session on shutdown");
        }
    }
}

fn build_ffmpeg_hls_args(
    abs_source: &Path,
    decision: &PlaybackDecision,
    start_secs: f64,
    max_bitrate_bps: Option<i64>,
    force_sw_h264: bool,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-v".into(),
        "warning".into(),
        "-probesize".into(),
        "4M".into(),
        "-analyzeduration".into(),
        "3M".into(),
    ];

    let is_remux = !force_sw_h264
        && decision.mode == PlaybackMode::DirectStreamRemux
        && decision.video_copy;

    if start_secs > 0.5 {
        // When stream-copying video (`-c:v copy`), `-noaccurate_seek` aligns BOTH video & audio
        // cleanly to the same keyframe instead of creating multi-second A/V start offsets!
        if is_remux {
            args.push("-noaccurate_seek".into());
        }
        args.extend(["-ss".into(), format!("{start_secs:.3}")]);
    }

    args.extend([
        "-i".into(),
        abs_source.to_string_lossy().to_string(),
        "-avoid_negative_ts".into(),
        "make_zero".into(),
        "-max_muxing_queue_size".into(),
        "1024".into(),
    ]);

    let is_audio_only = !decision.video_copy && decision.video_encoder.is_none() && !force_sw_h264;

    if is_audio_only {
        args.push("-vn".into());
        if let Some(aidx) = decision.selected_audio_index {
            args.extend(["-map".into(), format!("0:{aidx}")]);
        } else {
            args.extend(["-map".into(), "0:a:0".into()]);
        }
        args.extend([
            "-c:a".into(),
            "aac".into(),
            "-af".into(),
            "aresample=async=1".into(),
            "-b:a".into(),
            "256k".into(),
        ]);
    } else {
        let burn_in_sub = if !is_remux
            && !force_sw_h264
            && decision.subtitle_delivery == SubtitleDeliveryMode::BurnIn
        {
            decision.selected_subtitle_index
        } else {
            None
        };

        if let Some(sidx) = burn_in_sub {
            // Single video stream output via overlay filter (fixes duplicate `-map 0:v:0` bug!)
            args.extend([
                "-filter_complex".into(),
                format!("[0:v:0][0:{sidx}]overlay[vout]"),
                "-map".into(),
                "[vout]".into(),
            ]);
        } else {
            args.extend(["-map".into(), "0:v:0".into()]);
        }

        if let Some(aidx) = decision.selected_audio_index {
            args.extend(["-map".into(), format!("0:{aidx}")]);
        } else {
            args.extend(["-map".into(), "0:a:0?".into()]);
        }

        if is_remux {
            args.extend(["-c:v".into(), "copy".into()]);
            // Apple iOS/macOS Safari REQUIRES `hvc1` box tag when remuxing HEVC into fMP4 HLS!
            if decision
                .source_video_codec
                .as_deref()
                .map(|c| c.eq_ignore_ascii_case("hevc") || c.eq_ignore_ascii_case("h265"))
                .unwrap_or(false)
            {
                args.extend(["-tag:v".into(), "hvc1".into()]);
            }
        } else {
            let enc = if force_sw_h264 {
                "libx264"
            } else {
                decision.video_encoder.as_deref().unwrap_or("libx264")
            };
            args.extend(encoder_args(enc, max_bitrate_bps));
            // Force keyframes aligned to HLS segments for snappy mobile/TV startup & seeking
            args.extend(["-g".into(), "72".into(), "-keyint_min".into(), "36".into()]);
        }

        if !force_sw_h264 && decision.audio_copy {
            args.extend(["-c:a".into(), "copy".into()]);
        } else {
            args.extend([
                "-c:a".into(),
                "aac".into(),
                "-af".into(),
                "aresample=async=1".into(),
                "-ac".into(),
                "2".into(),
                "-b:a".into(),
                "192k".into(),
            ]);
        }
    }

    // Modern fMP4 HLS EVENT packaging tuned for fast first-frame startup from HDDs:
    // - `hls_playlist_type event`: forces iOS Safari, Android Chrome & hls.js to start at 0:00 (not live edge!)
    // - `hls_init_time 1` + `hls_time 4`: ultra-fast ~1s first segment, steady 4s segments afterwards!
    // - No `temp_file` on Windows so concurrent reads of `index.m3u8` never hit Win32 MoveFileEx locking!
    args.extend([
        "-f".into(),
        "hls".into(),
        "-hls_init_time".into(),
        "1".into(),
        "-hls_time".into(),
        "4".into(),
        "-hls_list_size".into(),
        "0".into(),
        "-hls_playlist_type".into(),
        "event".into(),
        "-start_number".into(),
        "0".into(),
        "-hls_segment_type".into(),
        "fmp4".into(),
        "-hls_fmp4_init_filename".into(),
        "init.mp4".into(),
        "-hls_flags".into(),
        "independent_segments".into(),
        "-hls_segment_filename".into(),
        "seg_%05d.m4s".into(),
        "index.m3u8".into(),
    ]);

    args
}

/// Strict allowlist of HLS segment/manifest filenames served over HTTP.
/// Blocks Windows drive-prefix traversal (`C:foo`, `C:lhmc.toml`), `..`, slashes, and logs.
pub fn is_valid_hls_filename(file_name: &str) -> bool {
    if file_name == "index.m3u8" || file_name == "init.mp4" {
        return true;
    }
    if let Some(rest) = file_name.strip_prefix("seg_") {
        if let Some(digits) = rest.strip_suffix(".m4s") {
            return (1..=8).contains(&digits.len())
                && digits.bytes().all(|b| b.is_ascii_digit());
        }
    }
    false
}

fn clear_hls_outputs(work_dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(work_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_file() {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn read_ffmpeg_log_tail(log_path: &Path) -> String {
    let Ok(text) = std::fs::read_to_string(log_path) else {
        return String::new();
    };
    text.lines()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::is_valid_hls_filename;

    #[test]
    fn hls_filename_allowlist_blocks_windows_drive_traversal_and_logs() {
        assert!(is_valid_hls_filename("index.m3u8"));
        assert!(is_valid_hls_filename("init.mp4"));
        assert!(is_valid_hls_filename("seg_00000.m4s"));
        assert!(is_valid_hls_filename("seg_12345.m4s"));

        assert!(!is_valid_hls_filename("C:lhmc.toml"));
        assert!(!is_valid_hls_filename("C:boot.ini"));
        assert!(!is_valid_hls_filename("ffmpeg.log"));
        assert!(!is_valid_hls_filename("../index.m3u8"));
        assert!(!is_valid_hls_filename("seg_abc.m4s"));
        assert!(!is_valid_hls_filename("seg_00000.m4s/foo"));
    }
}
