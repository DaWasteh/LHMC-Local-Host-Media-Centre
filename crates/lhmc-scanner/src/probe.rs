use std::path::Path;
use std::process::Command;

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ProbedMediaInfo {
    pub container_format: Option<String>,
    pub duration_ms: Option<i64>,
    pub bitrate_bps: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub video_codec: Option<String>,
    pub video_profile: Option<String>,
    pub video_bit_depth: Option<i64>,
    pub hdr_format: Option<String>,
    pub streams_json: String,
    pub chapters_json: String,
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    format: Option<FfprobeFormat>,
    #[serde(default)]
    streams: Vec<Value>,
    #[serde(default)]
    chapters: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    format_name: Option<String>,
    duration: Option<String>,
    bit_rate: Option<String>,
}

/// Runs `ffprobe` on a media file if available on PATH. Returns `None` gracefully if ffprobe
/// is unavailable or fails, so scanning never blocks on external binaries.
pub fn probe_file(path: &Path) -> Option<ProbedMediaInfo> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut cmd = Command::new("ffprobe");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd
        .args([
            "-v",
            "quiet",
            "-probesize",
            "4M",
            "-analyzeduration",
            "3M",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
            "-i",
        ])
        .arg(&abs)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout).ok()?;

    let (container_format, duration_ms, bitrate_bps) = if let Some(fmt) = parsed.format {
        let dur_ms = fmt
            .duration
            .as_deref()
            .and_then(|s| s.parse::<f64>().ok())
            .map(|secs| (secs * 1000.0).round() as i64);
        let br = fmt.bit_rate.as_deref().and_then(|s| s.parse::<i64>().ok());
        (fmt.format_name, dur_ms, br)
    } else {
        (None, None, None)
    };

    let video_stream = parsed
        .streams
        .iter()
        .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"));

    let mut width = None;
    let mut height = None;
    let mut video_codec = None;
    let mut video_profile = None;
    let mut video_bit_depth = None;
    let mut hdr_format = None;

    if let Some(vs) = video_stream {
        width = vs.get("width").and_then(Value::as_i64);
        height = vs.get("height").and_then(Value::as_i64);
        video_codec = vs
            .get("codec_name")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        video_profile = vs
            .get("profile")
            .and_then(Value::as_str)
            .map(|s| s.to_string());

        let pix_fmt = vs.get("pix_fmt").and_then(Value::as_str).unwrap_or("");
        video_bit_depth = vs
            .get("bits_per_raw_sample")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<i64>().ok())
            .or_else(|| {
                if pix_fmt.contains("10le") || pix_fmt.contains("10be") || pix_fmt.contains("p010") {
                    Some(10)
                } else if pix_fmt.contains("12le") || pix_fmt.contains("12be") {
                    Some(12)
                } else if !pix_fmt.is_empty() {
                    Some(8)
                } else {
                    None
                }
            });

        let transfer = vs.get("color_transfer").and_then(Value::as_str).unwrap_or("");
        let side_data_str = vs
            .get("side_data_list")
            .map(|v| v.to_string())
            .unwrap_or_default();

        hdr_format = Some(if side_data_str.contains("DOVI") || side_data_str.contains("Dolby Vision") {
            "dovi".to_string()
        } else if side_data_str.contains("HDR10+") {
            "hdr10+".to_string()
        } else if transfer == "smpte2084" {
            "hdr10".to_string()
        } else if transfer == "arib-std-b67" {
            "hlg".to_string()
        } else {
            "sdr".to_string()
        });
    }

    let streams_json = serde_json::to_string(&parsed.streams).unwrap_or_else(|_| "[]".into());
    let chapters_json = serde_json::to_string(&parsed.chapters).unwrap_or_else(|_| "[]".into());

    Some(ProbedMediaInfo {
        container_format,
        duration_ms,
        bitrate_bps,
        width,
        height,
        video_codec,
        video_profile,
        video_bit_depth,
        hdr_format,
        streams_json,
        chapters_json,
    })
}
