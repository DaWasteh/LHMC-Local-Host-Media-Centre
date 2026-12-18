use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tracing::debug;

/// Extracts an embedded subtitle track from a video container (e.g. `.mkv`) into the SSD cache:
/// - `target_format == "ass"` -> lossless `.ass` copy for pixel-perfect `JASSUB` anime rendering!
/// - `target_format == "vtt"` -> WebVTT conversion for native browser/Smart-TV `<track>` tags!
pub fn extract_embedded_subtitle(
    cache_root: &Path,
    content_hash: &str,
    video_path: &Path,
    stream_index: i64,
    target_format: &str,
) -> Option<(PathBuf, &'static str)> {
    if stream_index < 0 {
        return None;
    }
    let sub_dir = cache_root.join("subtitles");
    let _ = std::fs::create_dir_all(&sub_dir);

    let safe_hash: String = content_hash
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();

    let (ext, codec, mime) = match target_format.to_ascii_lowercase().as_str() {
        "ass" | "ssa" => ("ass", "ass", "text/x-ssa; charset=utf-8"),
        "srt" => ("srt", "srt", "application/x-subrip; charset=utf-8"),
        _ => ("vtt", "webvtt", "text/vtt; charset=utf-8"),
    };

    let dst = sub_dir.join(format!("{safe_hash}_s{stream_index}.{ext}"));
    if dst.exists() {
        return Some((dst, mime));
    }

    let abs_video = std::fs::canonicalize(video_path).unwrap_or_else(|_| video_path.to_path_buf());
    let tmp = sub_dir.join(format!(
        "{safe_hash}_s{stream_index}_{}.tmp.{ext}",
        uuid::Uuid::new_v4()
    ));
    let map_spec = format!("0:{stream_index}");
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let status = cmd
        .args(["-y", "-v", "error", "-probesize", "4M", "-analyzeduration", "3M", "-i"])
        .arg(&abs_video)
        .args(["-vn", "-an", "-map", &map_spec, "-c:s", codec])
        .arg(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .ok()?;

    if status.success() && tmp.exists() {
        let _ = std::fs::rename(&tmp, &dst);
        if dst.exists() {
            debug!(dst = %dst.display(), stream = stream_index, "Extracted embedded subtitle track");
            return Some((dst, mime));
        }
    }
    let _ = std::fs::remove_file(&tmp);
    None
}

/// Extracts all embedded font attachments (`.ttf`, `.otf`, `.woff`) from an anime `.mkv` into the
/// SSD cache so `JASSUB` (WASM `libass`) renders authentic fansub typography in web/Smart-TV clients.
pub fn extract_mkv_fonts(
    cache_root: &Path,
    content_hash: &str,
    video_path: &Path,
) -> Vec<PathBuf> {
    let safe_hash: String = content_hash
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let font_dir = cache_root.join("fonts").join(&safe_hash);
    let marker = font_dir.join(".extracted");

    if !marker.exists() {
        let _ = std::fs::create_dir_all(&font_dir);
        let abs_video =
            std::fs::canonicalize(video_path).unwrap_or_else(|_| video_path.to_path_buf());
        let mut cmd = Command::new("ffmpeg");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let _ = cmd
            .current_dir(&font_dir)
            .args(["-y", "-v", "error", "-dump_attachment:t", "", "-i"])
            .arg(&abs_video)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        // [SEC-M5] Immediately purge any non-font attachments dumped from untrusted MKVs!
        if let Ok(rd) = std::fs::read_dir(&font_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() && !is_font_path(&p) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        let _ = std::fs::write(&marker, b"ok");
    }

    std::fs::read_dir(&font_dir)
        .ok()
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file() && is_font_path(p))
                .collect()
        })
        .unwrap_or_default()
}

fn is_font_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "woff" | "woff2"
            )
        })
        .unwrap_or(false)
}

/// Converts a standard SubRip (`.srt`) string to WebVTT (`WEBVTT`) instantaneously in memory.
pub fn srt_to_webvtt(srt: &str) -> String {
    let mut out = String::with_capacity(srt.len() + 16);
    out.push_str("WEBVTT\n\n");
    for line in srt.replace("\r\n", "\n").lines() {
        if line.contains("-->") {
            out.push_str(&line.replace(',', "."));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}
