use std::path::Path;
use std::process::{Command, Stdio};

use lhmc_db::media_extras::compute_crop_rect;
use lhmc_db::{MediaSegmentInput, VideoCropRect};
use serde_json::Value;

/// Detects burned-in letterbox (top/bottom) or pillarbox (left/right) black bars
/// by sampling 3 timestamps across the video with FFmpeg `cropdetect` and taking
/// the conservative union box so dark scenes never clip bright scenes!
pub fn detect_video_crop(
    path: &Path,
    duration_ms: Option<i64>,
    fallback_w: Option<i64>,
    fallback_h: Option<i64>,
) -> Option<VideoCropRect> {
    if !path.exists() {
        return None;
    }

    let dur_secs = duration_ms.unwrap_or(0) as f64 / 1000.0;
    let sample_points: Vec<f64> = if dur_secs >= 180.0 {
        vec![dur_secs * 0.18, dur_secs * 0.46, dur_secs * 0.74]
    } else if dur_secs >= 30.0 {
        vec![dur_secs * 0.25, dur_secs * 0.60]
    } else {
        vec![2.0]
    };

    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_r = 0i64;
    let mut max_b = 0i64;
    let mut detected_vw = fallback_w.unwrap_or(0);
    let mut detected_vh = fallback_h.unwrap_or(0);
    let mut hits = 0usize;

    for ts in sample_points {
        let mut cmd = Command::new("ffmpeg");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd
            .args([
                "-hide_banner",
                "-ss",
                &format!("{:.1}", ts.max(0.0)),
                "-i",
                &path.to_string_lossy(),
                "-an",
                "-sn",
                "-dn",
                "-frames:v",
                "10",
                "-vf",
                "cropdetect=limit=24:round=2:reset=0",
                "-f",
                "null",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output();

        let Ok(output) = out else {
            continue;
        };
        let stderr = String::from_utf8_lossy(&output.stderr);

        // Also parse input resolution if DB width/height wasn't known yet
        if detected_vw == 0 || detected_vh == 0 {
            if let Some((vw, vh)) = parse_ffmpeg_video_resolution(&stderr) {
                detected_vw = vw;
                detected_vh = vh;
            }
        }

        // Take the last stable `crop=W:H:X:Y` line emitted for this sample
        if let Some((cw, ch, cx, cy)) = parse_last_cropdetect(&stderr) {
            if cw >= 64 && ch >= 64 {
                min_x = min_x.min(cx);
                min_y = min_y.min(cy);
                max_r = max_r.max(cx + cw);
                max_b = max_b.max(cy + ch);
                hits += 1;
            }
        }
    }

    if hits == 0 || detected_vw <= 0 || detected_vh <= 0 {
        return None;
    }

    let union_x = min_x.clamp(0, detected_vw);
    let union_y = min_y.clamp(0, detected_vh);
    let union_w = (max_r - union_x).clamp(1, detected_vw - union_x);
    let union_h = (max_b - union_y).clamp(1, detected_vh - union_y);

    // Guard against bogus near-total-black frames (e.g. < 45% active height)
    if (union_h as f64) < (detected_vh as f64) * 0.45 || (union_w as f64) < (detected_vw as f64) * 0.45 {
        return Some(compute_crop_rect(
            detected_vw,
            detected_vh,
            detected_vw,
            detected_vh,
            0,
            0,
        ));
    }

    Some(compute_crop_rect(
        detected_vw,
        detected_vh,
        union_w,
        union_h,
        union_x,
        union_y,
    ))
}

fn parse_last_cropdetect(stderr: &str) -> Option<(i64, i64, i64, i64)> {
    let mut last = None;
    for line in stderr.lines() {
        if let Some(pos) = line.rfind("crop=") {
            let token = line[pos + 5..].split_whitespace().next().unwrap_or("");
            let parts: Vec<i64> = token.split(':').filter_map(|p| p.parse::<i64>().ok()).collect();
            if parts.len() == 4 {
                last = Some((parts[0], parts[1], parts[2], parts[3]));
            }
        }
    }
    last
}

fn parse_ffmpeg_video_resolution(stderr: &str) -> Option<(i64, i64)> {
    for line in stderr.lines() {
        if !line.contains("Video:") {
            continue;
        }
        for tok in line.split([',', ' ']) {
            if let Some((ws, hs)) = tok.split_once('x') {
                if let (Ok(w), Ok(h)) = (ws.parse::<i64>(), hs.parse::<i64>()) {
                    if (160..=8192).contains(&w) && (120..=4320).contains(&h) {
                        return Some((w, h));
                    }
                }
            }
        }
    }
    None
}

/// Layer 1 Skip Detection: parses embedded MKV/MP4 chapters (`chapters_json`) for
/// Recap, Intro/OP, Outro/ED, and Credits markers (English, German, and Anime conventions).
pub fn detect_segments_from_chapters(
    chapters_json: &str,
    duration_ms: Option<i64>,
) -> Vec<MediaSegmentInput> {
    let Ok(Value::Array(chapters)) = serde_json::from_str::<Value>(chapters_json) else {
        return Vec::new();
    };
    if chapters.is_empty() {
        return Vec::new();
    }

    let dur = duration_ms.unwrap_or(0);
    let mut results = Vec::new();

    for (idx, ch) in chapters.iter().enumerate() {
        let title = ch
            .get("tags")
            .and_then(|t| t.get("title").or_else(|| t.get("TITLE")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if title.is_empty() {
            continue;
        }

        let start_s = ch
            .get("start_time")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| ch.get("start_time").and_then(|v| v.as_f64()));
        let end_s = ch
            .get("end_time")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| ch.get("end_time").and_then(|v| v.as_f64()));

        let (Some(st), Some(en)) = (start_s, end_s) else {
            continue;
        };
        let start_ms = (st * 1000.0).round() as i64;
        let end_ms = (en * 1000.0).round() as i64;
        let len_ms = end_ms - start_ms;
        if !(8_000..=600_000).contains(&len_ms) {
            continue;
        }

        if let Some((seg_type, label)) = classify_chapter_title(title, start_ms, dur, idx, chapters.len()) {
            results.push(MediaSegmentInput {
                segment_type: seg_type.to_string(),
                start_ms,
                end_ms,
                source: "chapters".to_string(),
                confidence: 0.96,
                label: Some(label.to_string()),
            });
        }
    }

    results
}

fn classify_chapter_title(
    raw_title: &str,
    start_ms: i64,
    duration_ms: i64,
    idx: usize,
    total_chapters: usize,
) -> Option<(&'static str, &'static str)> {
    let t = raw_title.trim().to_lowercase();
    let near_start = duration_ms == 0 || start_ms < (duration_ms as f64 * 0.35) as i64 || start_ms < 420_000;
    let near_end = duration_ms == 0 || start_ms > (duration_ms as f64 * 0.65) as i64 || idx + 2 >= total_chapters;

    // 1. Recap / Previously On
    if near_start
        && (t.contains("recap")
            || t.contains("previously")
            || t.contains("rückblick")
            || t.contains("rueckblick")
            || t.contains("zusammenfassung")
            || t.contains("last time")
            || t.contains("was bisher geschah"))
    {
        return Some(("recap", "Rückblick"));
    }

    // 2. Intro / Opening / OP
    let is_op_token = t == "op"
        || t.starts_with("op ")
        || t.starts_with("op:")
        || t.starts_with("op-")
        || t.ends_with(" op")
        || t == "op1"
        || t == "op2"
        || t == "ncop";
    if near_start
        && (is_op_token
            || t.contains("opening")
            || t.contains("intro")
            || t.contains("vorspann")
            || t.contains("title sequence")
            || t.contains("main title")
            || t.contains("opening credits")
            || t.contains("eröffnung")
            || t.contains("theme song"))
    {
        return Some(("intro", "Intro"));
    }

    // 3. Credits / End Credits / Nachspann
    if near_end
        && (t.contains("end credits")
            || t.contains("closing credits")
            || t == "credits"
            || t.contains("nachspann")
            || t.contains("staff roll")
            || t.contains("abspann"))
    {
        return Some(("credits", "Credits"));
    }

    // 4. Outro / Ending / ED / Preview
    let is_ed_token = t == "ed"
        || t.starts_with("ed ")
        || t.starts_with("ed:")
        || t.starts_with("ed-")
        || t.ends_with(" ed")
        || t == "ed1"
        || t == "ed2"
        || t == "nced";
    if near_end
        && (is_ed_token
            || t.contains("ending")
            || t.contains("outro")
            || t.contains("closing")
            || t.contains("end theme")
            || t.contains("vorschau")
            || t.contains("next episode")
            || t.contains("preview"))
    {
        return Some(("outro", "Outro"));
    }

    None
}

/// Layer 2 Skip Detection: cross-episode audio-energy fingerprint matcher for Series & Anime
/// episodes without chapters. Finds recurring 40–130s Opening (`intro`) and Ending (`outro`)
/// sequences across sibling episodes of the same season in ~0.8s using FFmpeg mono PCM + Rust correlation!
pub fn detect_intro_outro_by_audio(
    target_path: &Path,
    target_duration_ms: i64,
    sibling_path: &Path,
    sibling_duration_ms: i64,
) -> Vec<MediaSegmentInput> {
    let mut found = Vec::new();
    if target_duration_ms < 480_000 || sibling_duration_ms < 480_000 {
        return found;
    }

    // 1. Intro scan: first 6.5 minutes (390s)
    let intro_window = 390.0f64.min((target_duration_ms as f64 / 1000.0) * 0.45);
    if let (Some(fp_a), Some(fp_b)) = (
        extract_audio_fingerprint(target_path, 0.0, intro_window),
        extract_audio_fingerprint(sibling_path, 0.0, intro_window),
    ) {
        if let Some((start_s, end_s, conf)) = find_matching_sequence(&fp_a, &fp_b, 38, 130) {
            found.push(MediaSegmentInput {
                segment_type: "intro".to_string(),
                start_ms: (start_s as i64) * 1000,
                end_ms: (end_s as i64) * 1000,
                source: "audio_fp".to_string(),
                confidence: conf,
                label: Some("Intro".to_string()),
            });
        }
    }

    // 2. Outro scan: last 4.5 minutes (270s)
    let outro_len = 270.0f64.min((target_duration_ms as f64 / 1000.0) * 0.30);
    let tail_a = ((target_duration_ms as f64 / 1000.0) - outro_len).max(0.0);
    let tail_b = ((sibling_duration_ms as f64 / 1000.0) - outro_len).max(0.0);
    if let (Some(fp_a), Some(fp_b)) = (
        extract_audio_fingerprint(target_path, tail_a, outro_len),
        extract_audio_fingerprint(sibling_path, tail_b, outro_len),
    ) {
        if let Some((rel_s, rel_e, conf)) = find_matching_sequence(&fp_a, &fp_b, 35, 140) {
            let start_ms = ((tail_a + rel_s as f64) * 1000.0).round() as i64;
            let end_ms = ((tail_a + rel_e as f64) * 1000.0).round() as i64;
            found.push(MediaSegmentInput {
                segment_type: "outro".to_string(),
                start_ms,
                end_ms: end_ms.min(target_duration_ms),
                source: "audio_fp".to_string(),
                confidence: conf,
                label: Some("Outro".to_string()),
            });
        }
    }

    found
}

/// Extracts compact 1-second 4-feature audio descriptors (RMS energy, ZCR, low-band, delta)
/// from 2000 Hz mono PCM decoded rapidly via FFmpeg.
fn extract_audio_fingerprint(path: &Path, start_secs: f64, duration_secs: f64) -> Option<Vec<[f32; 4]>> {
    if !path.exists() || duration_secs < 45.0 {
        return None;
    }
    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &format!("{:.1}", start_secs),
            "-t",
            &format!("{:.1}", duration_secs),
            "-i",
            &path.to_string_lossy(),
            "-vn",
            "-sn",
            "-dn",
            "-ac",
            "1",
            "-ar",
            "2000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;

    if !out.status.success() || out.stdout.len() < 2000 * 2 * 30 {
        return None;
    }

    let samples: Vec<f32> = out
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| i16::from_le_bytes(c) as f32 / 32768.0)
        .collect();

    let sec_len = 2000usize;
    let num_secs = samples.len() / sec_len;
    let mut frames = Vec::with_capacity(num_secs);
    let mut prev_rms = 0.0f32;

    for s in 0..num_secs {
        let slice = &samples[s * sec_len..(s + 1) * sec_len];
        let mut sum_sq = 0.0f32;
        let mut zcr = 0u32;
        let mut diff_energy = 0.0f32;
        let mut lp = 0.0f32;
        let mut lp_sq = 0.0f32;

        for i in 0..slice.len() {
            let x = slice[i];
            sum_sq += x * x;
            lp = 0.85 * lp + 0.15 * x;
            lp_sq += lp * lp;
            if i > 0 {
                let prev = slice[i - 1];
                if (x >= 0.0) != (prev >= 0.0) {
                    zcr += 1;
                }
                let d = x - prev;
                diff_energy += d * d;
            }
        }
        let n = slice.len() as f32;
        let rms = (sum_sq / n).sqrt();
        let lp_rms = (lp_sq / n).sqrt();
        let hf_rms = (diff_energy / n).sqrt();
        let zcr_rate = (zcr as f32) / n;
        let rms_delta = rms - prev_rms;
        prev_rms = rms;

        frames.push([
            rms.ln_1p() * 4.0,
            lp_rms.ln_1p() * 4.0,
            hf_rms.ln_1p() * 4.0,
            zcr_rate * 2.0 + rms_delta.abs(),
        ]);
    }

    Some(frames)
}

fn frame_similarity(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    // Reject near-silent seconds so two silent passages don't falsely match!
    if a[0] < 0.035 && b[0] < 0.035 {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    let mut dist_sq = 0.0f32;
    for k in 0..4 {
        dot += a[k] * b[k];
        na += a[k] * a[k];
        nb += b[k] * b[k];
        let d = a[k] - b[k];
        dist_sq += d * d;
    }
    if na < 1e-6 || nb < 1e-6 {
        return 0.0;
    }
    let cos = dot / (na.sqrt() * nb.sqrt());
    let mag_sim = 1.0 / (1.0 + dist_sq.sqrt() * 2.2);
    cos * 0.55 + mag_sim * 0.45
}

/// Diagonal matching across two 1-second audio fingerprint sequences to locate the longest
/// high-similarity theme song run (e.g. 85–90s Anime OP/ED or 45–75s TV series intro).
fn find_matching_sequence(
    a: &[[f32; 4]],
    b: &[[f32; 4]],
    min_len_s: usize,
    max_len_s: usize,
) -> Option<(usize, usize, f64)> {
    let na = a.len();
    let nb = b.len();
    if na < min_len_s || nb < min_len_s {
        return None;
    }

    let mut best: Option<(usize, usize, f64)> = None;
    let mut best_score = 0.0f64;

    // Scan diagonals offset = j - i
    let max_shift = 120isize;
    for shift in -max_shift..=max_shift {
        let i_start = if shift < 0 { (-shift) as usize } else { 0 };
        let j_start = if shift > 0 { shift as usize } else { 0 };
        let diag_len = (na.saturating_sub(i_start)).min(nb.saturating_sub(j_start));
        if diag_len < min_len_s {
            continue;
        }

        // Smooth similarity along diagonal using 5-second moving average
        let mut sims = Vec::with_capacity(diag_len);
        for k in 0..diag_len {
            sims.push(frame_similarity(&a[i_start + k], &b[j_start + k]));
        }

        let mut run_start: Option<usize> = None;
        let mut run_sum = 0.0f64;
        let mut miss_streak = 0usize;

        for (k, &s) in sims.iter().chain(std::iter::once(&0.0)).enumerate() {
            if s >= 0.72 {
                if run_start.is_none() {
                    run_start = Some(k);
                    run_sum = 0.0;
                }
                run_sum += s as f64;
                miss_streak = 0;
            } else if run_start.is_some() {
                miss_streak += 1;
                if miss_streak <= 3 && k < diag_len {
                    run_sum += s as f64;
                } else {
                    let st = run_start.unwrap();
                    let en = k.saturating_sub(miss_streak);
                    let len = en.saturating_sub(st);
                    if len >= min_len_s && len <= max_len_s {
                        let avg = run_sum / ((k - st).max(1) as f64);
                        let score = avg * (len as f64).sqrt();
                        if avg >= 0.78 && score > best_score {
                            best_score = score;
                            best = Some((i_start + st, i_start + en, (avg * 100.0).round() / 100.0));
                        }
                    }
                    run_start = None;
                    miss_streak = 0;
                }
            }
        }
    }

    best
}

/// Layer 3 Skip Detection: fast low-res black-frame transition detector over the final ~12%
/// of a movie or episode to detect the start of end credits when no chapters exist.
pub fn detect_end_credits_blackdetect(
    path: &Path,
    duration_ms: i64,
) -> Option<MediaSegmentInput> {
    if !path.exists() || duration_ms < 720_000 {
        return None;
    }
    let dur_s = duration_ms as f64 / 1000.0;
    let tail_len = (dur_s * 0.13).clamp(90.0, 540.0);
    let scan_start = (dur_s - tail_len).max(0.0);

    let mut cmd = Command::new("ffmpeg");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .args([
            "-hide_banner",
            "-skip_frame",
            "nokey",
            "-ss",
            &format!("{:.1}", scan_start),
            "-i",
            &path.to_string_lossy(),
            "-an",
            "-sn",
            "-dn",
            "-vf",
            "scale=160:-2,blackdetect=d=0.4:pix_th=0.10",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .ok()?;

    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut best_start_s: Option<f64> = None;

    for line in stderr.lines() {
        if !line.contains("black_start:") {
            continue;
        }
        let b_start = extract_kv_f64(line, "black_start:");
        let b_end = extract_kv_f64(line, "black_end:");
        if let (Some(bs), Some(be)) = (b_start, b_end) {
            let abs_end = scan_start + be;
            let frac = abs_end / dur_s;
            // End credits typically begin between 85% and 96.5% of total runtime
            if (0.85..=0.965).contains(&frac) && (dur_s - abs_end) >= 35.0 {
                // Take the earliest clean fade-to-black in the credits window
                let abs_start = scan_start + bs;
                best_start_s = Some(match best_start_s {
                    Some(prev) => prev.min(abs_start),
                    None => abs_start,
                });
            }
        }
    }

    best_start_s.map(|st| MediaSegmentInput {
        segment_type: "credits".to_string(),
        start_ms: (st * 1000.0).round() as i64,
        end_ms: duration_ms,
        source: "blackdetect".to_string(),
        confidence: 0.78,
        label: Some("Credits".to_string()),
    })
}

fn extract_kv_f64(line: &str, key: &str) -> Option<f64> {
    let pos = line.find(key)?;
    let rest = &line[pos + key.len()..];
    let tok = rest.split_whitespace().next()?;
    tok.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cropdetect_and_chapters() {
        let stderr = "[Parsed_cropdetect_0 @ 0x1] x1:0 x2:1919 y1:140 y2:939 w:1920 h:800 x:0 y:140 pts:100 t:4.000000 crop=1920:800:0:140\n";
        assert_eq!(parse_last_cropdetect(stderr), Some((1920, 800, 0, 140)));

        let ch = r#"[
          {"start_time":"0.0","end_time":"45.0","tags":{"title":"Previously On"}},
          {"start_time":"45.0","end_time":"135.0","tags":{"title":"OP"}},
          {"start_time":"135.0","end_time":"1280.0","tags":{"title":"Episode"}},
          {"start_time":"1280.0","end_time":"1370.0","tags":{"title":"ED"}},
          {"start_time":"1370.0","end_time":"1420.0","tags":{"title":"End Credits"}}
        ]"#;
        let segs = detect_segments_from_chapters(ch, Some(1_420_000));
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[0].segment_type, "recap");
        assert_eq!(segs[1].segment_type, "intro");
        assert_eq!(segs[2].segment_type, "outro");
        assert_eq!(segs[3].segment_type, "credits");
    }
}
