use std::process::Command;

use serde::{Deserialize, Serialize};
use tracing::info;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareCapabilities {
    pub ffmpeg_available: bool,
    pub ffprobe_available: bool,
    pub h264_encoders: Vec<String>,
    pub hevc_encoders: Vec<String>,
    pub preferred_h264_encoder: String,
    pub preferred_hevc_encoder: Option<String>,
}

impl HardwareCapabilities {
    /// Probes `ffmpeg -encoders` once at server startup to detect GPU hardware acceleration
    /// (NVIDIA NVENC, Intel QSV, AMD AMF, Linux VAAPI, macOS VideoToolbox) with clean libx264 fallback.
    pub fn detect() -> Self {
        let mut ffprobe_cmd = Command::new("ffprobe");
        ffprobe_cmd
            .arg("-version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            ffprobe_cmd.creation_flags(0x0800_0000);
        }
        let ffprobe_available = ffprobe_cmd.status().map(|s| s.success()).unwrap_or(false);

        let mut enc_cmd = Command::new("ffmpeg");
        enc_cmd
            .args(["-hide_banner", "-encoders"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            enc_cmd.creation_flags(0x0800_0000);
        }
        let output = match enc_cmd.output() {
            Ok(o) if o.status.success() => o,
            _ => {
                return Self {
                    ffmpeg_available: false,
                    ffprobe_available,
                    h264_encoders: vec![],
                    hevc_encoders: vec![],
                    preferred_h264_encoder: "libx264".into(),
                    preferred_hevc_encoder: None,
                };
            }
        };

        let text = String::from_utf8_lossy(&output.stdout);
        let h264_candidates = [
            "h264_nvenc",
            "h264_qsv",
            "h264_amf",
            "h264_videotoolbox",
            "h264_vaapi",
            "libx264",
        ];
        let hevc_candidates = [
            "hevc_nvenc",
            "hevc_qsv",
            "hevc_amf",
            "hevc_videotoolbox",
            "hevc_vaapi",
            "libx265",
        ];

        let h264_encoders: Vec<String> = h264_candidates
            .iter()
            .filter(|enc| text.contains(*enc))
            .map(|s| s.to_string())
            .collect();
        let hevc_encoders: Vec<String> = hevc_candidates
            .iter()
            .filter(|enc| text.contains(*enc))
            .map(|s| s.to_string())
            .collect();

        // Actually verify hardware encoders work on this machine (ffmpeg lists nvenc/qsv/amf
        // even when no NVIDIA/Intel/AMD GPU is installed, so run a 1-frame null test!).
        let preferred_h264 = h264_encoders
            .iter()
            .find(|enc| enc.as_str() != "libx264" && test_encoder_usable(enc))
            .cloned()
            .unwrap_or_else(|| "libx264".to_string());

        let preferred_hevc = hevc_encoders
            .iter()
            .find(|enc| enc.as_str() != "libx265" && test_encoder_usable(enc))
            .cloned()
            .or_else(|| {
                if hevc_encoders.iter().any(|e| e == "libx265") {
                    Some("libx265".to_string())
                } else {
                    None
                }
            });

        info!(
            preferred_h264 = %preferred_h264,
            preferred_hevc = ?preferred_hevc,
            ffprobe = ffprobe_available,
            "Probed FFmpeg hardware acceleration capabilities"
        );

        Self {
            ffmpeg_available: true,
            ffprobe_available,
            h264_encoders,
            hevc_encoders,
            preferred_h264_encoder: preferred_h264,
            preferred_hevc_encoder: preferred_hevc,
        }
    }
}

/// Runs a tiny 1-frame 640x360 null encode (~80 ms) to verify whether a GPU encoder
/// (NVENC/QSV/AMF/VAAPI/VideoToolbox) actually initializes on the current host hardware.
fn test_encoder_usable(encoder: &str) -> bool {
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args([
        "-hide_banner",
        "-v",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=c=black:s=640x360:d=0.05",
        "-frames:v",
        "1",
        "-c:v",
        encoder,
        "-f",
        "null",
        "-",
    ])
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .status()
    .map(|s| s.success())
    .unwrap_or(false)
}

/// Returns tuned real-time streaming flags for the selected video encoder.
pub fn encoder_args(encoder: &str, max_bitrate_bps: Option<i64>) -> Vec<String> {
    let mut args = vec!["-c:v".to_string(), encoder.to_string()];
    match encoder {
        "h264_nvenc" | "hevc_nvenc" => {
            args.extend([
                "-preset".into(),
                "p4".into(),
                "-tune".into(),
                "ll".into(),
                "-rc".into(),
                "vbr".into(),
                "-cq".into(),
                "22".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
        "h264_qsv" | "hevc_qsv" => {
            args.extend([
                "-preset".into(),
                "fast".into(),
                "-global_quality".into(),
                "22".into(),
                "-pix_fmt".into(),
                "nv12".into(),
            ]);
            if encoder == "h264_qsv" {
                args.extend(["-profile:v".into(), "main".into()]);
            }
        }
        "h264_amf" | "hevc_amf" => {
            args.extend([
                "-quality".into(),
                "balanced".into(),
                "-rc".into(),
                "cqp".into(),
                "-qp_i".into(),
                "21".into(),
                "-qp_p".into(),
                "22".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
        "h264_videotoolbox" | "hevc_videotoolbox" => {
            args.extend([
                "-realtime".into(),
                "true".into(),
                "-q:v".into(),
                "65".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
        _ => {
            args.extend([
                "-preset".into(),
                "veryfast".into(),
                "-profile:v".into(),
                "main".into(),
                "-crf".into(),
                "21".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
            ]);
        }
    }

    if let Some(br) = max_bitrate_bps {
        if br >= 500_000 {
            let kbps = br / 1000;
            args.extend([
                "-maxrate".into(),
                format!("{kbps}k"),
                "-bufsize".into(),
                format!("{}k", kbps * 2),
            ]);
        }
    }

    args
}
